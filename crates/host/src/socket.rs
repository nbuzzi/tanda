//! TCP and UDP for programs, with nothing underneath but the system.
//!
//! No call to the system waits: every socket gives up at once when there is nothing to do, and `LocalHost::until` waits in short pieces,
//! between which it looks at the clock, at whether the run was stopped and at whether the socket was closed. No lock is held while
//! waiting, except the one that keeps two threads from mixing what they write.
use crate::grants::{not_allowed, refused, undeclared};
use crate::{lock, store, wrong, LocalHost};
use std::collections::{BTreeMap, HashMap};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tanda_core::net::{self, Host, Local};
use tanda_core::open::{Kind, Thing};
use tanda_core::{Effect, Error, Value};

/// A longer wait is made of pieces of this length, so everything that ends one is noticed after this time at the latest.
pub const PIECE: Duration = Duration::from_millis(50);
/// To find a name and reach it
const REACH: Duration = Duration::from_secs(30);
/// Most that one `read` gives
const CHUNK: usize = 64 << 10;
/// Most that is given to the system at once. Windows takes any size when there is any room, and keeps it all in memory.
const SEND: usize = 64 << 10;
/// The longest line of `read_line`, without its end. The other side decides how much it sends, so this is no limit of the program (R009).
const LINE: usize = 1 << 20;
/// The most that fits into one packet of UDP over IPv4
const PACKET: usize = 65_507;
/// So many addresses are remembered for `receive` and `reply`.
const PEERS: usize = 10_000;
/// An address that does not answer gets this long before the next one of the same name is tried too.
const NEXT: Duration = Duration::from_millis(250);
/// So long `accept` waits when too much is open, and with an error, so that a loop that tries again does not keep a processor busy.
const FULL: Duration = Duration::from_secs(1);
/// So many packets or connections that are not for the program are dropped before the clock is looked at again.
const SKIP: usize = 1000;
/// The addresses of a name are used for this long. Whoever moves a server keeps the old address for longer than that.
const FRESH: Duration = Duration::from_secs(10);
/// So many names are remembered.
const NAMES: usize = 100;

fn network(msg: String) -> Error {
    Error::new("R013", msg)
}

thread_local! {
    static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

// ---- what is kept ----

pub struct Tcp {
    stream: Arc<TcpStream>,
    leaving: Arc<Leaving>,
    closed: AtomicBool,
    /// What came and was not asked for yet
    input: Mutex<Input>,
    writes: Mutex<Writes>,
    turn: Condvar,
}

impl Tcp {
    fn new(stream: TcpStream, leaving: &Arc<Leaving>) -> io::Result<Tcp> {
        stream.set_nonblocking(true)?;
        // A program writes whole messages, and waiting for more only makes them late. Not every system can: then it is slower.
        let _ = stream.set_nodelay(true);
        Ok(Tcp {
            stream: Arc::new(stream),
            leaving: leaving.clone(),
            closed: AtomicBool::new(false),
            input: Mutex::default(),
            writes: Mutex::default(),
            turn: Condvar::new(),
        })
    }
}

impl Thing for Tcp {
    fn close(&self) {
        self.closed.store(true, SeqCst);
        self.turn.notify_all();
        self.leaving.add(&self.stream);
    }
}

/// Does somebody write, and how many wait for `turn` until that one is done?
#[derive(Default)]
struct Writes {
    busy: bool,
    waiting: u32,
}

/// One thread writes as long as this is there.
struct Turn<'a>(&'a Tcp);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut writes = lock(&self.0.writes);
        writes.busy = false;
        let waiting = writes.waiting > 0;
        drop(writes);
        // Waking costs a call to the system also when nobody sleeps, and that is nearly always.
        if waiting {
            self.0.turn.notify_one();
        }
    }
}

/// When a connection is closed while the other side still sends, or before everything was read, the system tells the other side to forget
/// all of it, also what it has not read yet. So only sending ends at first, and what comes is dropped until the other side closes too, or
/// is quiet for `QUIET`. An outside that never stops gets `LONG` and `MOST`. All connections of a run do this at the same time.
#[derive(Default)]
pub struct Leaving {
    state: Mutex<State>,
    news: Condvar,
}

const QUIET: Duration = Duration::from_millis(200);
const LONG: Duration = Duration::from_secs(2);
const MOST: usize = 16 << 20;
/// So many wait while the program goes on. The oldest ones are closed first.
const WAITING: usize = 64;

#[derive(Default)]
struct State {
    list: Vec<Last>,
    /// Is there a thread that looks after them?
    works: bool,
    /// The run is ending, and nobody opens anything more.
    all: bool,
    stopped: bool,
}

struct Last {
    stream: Arc<TcpStream>,
    since: Instant,
    heard: Instant,
    bytes: usize,
}

impl Last {
    /// Drops what came, and says if this is over.
    fn done(&mut self) -> bool {
        let now = Instant::now();
        let mut buffer = [0; 16 << 10];
        for _ in 0..16 {
            match (&*self.stream).read(&mut buffer) {
                Ok(0) => return true,
                Ok(n) => (self.bytes, self.heard) = (self.bytes + n, now),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return now - self.heard >= QUIET || now - self.since >= LONG,
                Err(_) => return true,
            }
            if self.bytes > MOST {
                return true;
            }
        }
        now - self.since >= LONG
    }
}

impl Leaving {
    fn add(self: &Arc<Self>, stream: &Arc<TcpStream>) {
        // An error means that there is no connection any more.
        if lock(&self.state).stopped || stream.shutdown(Shutdown::Write).is_err() {
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        let now = Instant::now();
        let mut last = Last { stream: stream.clone(), since: now, heard: now, bytes: 0 };
        // Often the other side was first.
        if last.done() {
            return;
        }
        let mut state = lock(&self.state);
        state.list.push(last);
        if !state.works {
            let me = self.clone();
            state.works = std::thread::Builder::new().spawn(move || me.work()).is_ok();
            if !state.works {
                state.list.clear();
            }
        }
    }

    fn work(&self) {
        let mut mine: Vec<Last> = vec![];
        loop {
            // Not while the lock is held: closing another one must not wait for this.
            mine.retain_mut(|last| !last.done());
            let mut state = lock(&self.state);
            mine.append(&mut state.list);
            if state.stopped {
                mine.clear();
            }
            if mine.is_empty() {
                state.works = false;
                self.news.notify_all();
                return;
            }
            if !state.all && mine.len() > WAITING {
                mine.drain(..mine.len() - WAITING);
            }
            drop(self.news.wait_timeout(state, Duration::from_millis(10)));
        }
    }

    /// From here on all of them may wait at the same time.
    pub fn all(&self) {
        lock(&self.state).all = true;
    }
    /// Until none is left. Each of them has its limits, and they do not add up.
    pub fn wait(&self) {
        let state = lock(&self.state);
        drop(self.news.wait_timeout_while(state, LONG * 2, |state| state.works && !state.stopped));
    }
    /// Closes all of them at once, and those that come later too.
    pub fn stop(&self) {
        lock(&self.state).stopped = true;
        self.news.notify_all();
    }
}

#[derive(Default)]
struct Input {
    bytes: Vec<u8>,
    /// What was given away already
    start: usize,
    /// Up to here there is no end of a line.
    seen: usize,
    /// An error that `wait` found, for the next one who reads
    error: Option<io::Error>,
    /// The connection broke, and somebody reads that or will. Not every system says it only once, so nothing is read after it.
    over: bool,
    /// The rest of a line that was too long still comes, and nobody gets it.
    skips: bool,
}

/// Is there nothing yet? Everything else is an answer, also an error.
fn nothing(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

impl Input {
    /// More from the other side, after what is there already
    fn more(&mut self, mut stream: &TcpStream, buffer: &mut [u8]) -> io::Result<usize> {
        let read = match self.error.take() {
            Some(e) => Err(e),
            None if self.over => Ok(0),
            None => stream.read(buffer),
        };
        self.over |= read.as_ref().is_err_and(|e| !nothing(e));
        read
    }
    fn left(&self) -> &[u8] {
        &self.bytes[self.start..]
    }
    fn take(&mut self, n: usize) -> Vec<u8> {
        let out = self.left()[..n].to_vec();
        self.pass(n);
        out
    }
    fn pass(&mut self, n: usize) {
        self.start += n;
        self.seen = self.start;
        // Moving the rest is only worth it when it is the smaller part.
        if self.start * 2 >= self.bytes.len() {
            self.bytes.drain(..self.start);
            (self.start, self.seen) = (0, 0);
            // After a long line many connections would keep much for nothing.
            if self.bytes.capacity() > CHUNK && self.bytes.len() < CHUNK / 2 {
                self.bytes.shrink_to(CHUNK / 2);
            }
        }
    }
    /// Drops the line that begins here, also what of it has not come yet. After this the next one begins.
    fn skip(&mut self) {
        let end = self.left().iter().position(|b| *b == b'\n');
        self.skips = end.is_none();
        self.pass(end.map_or(self.left().len(), |i| i + 1));
    }
    /// Reads on until the first line is whole, or the other side has ended, and says how long it is with its end. None is one that is too
    /// long. It stays there until `skip`, so the next call says the same.
    fn line(&mut self, stream: &TcpStream) -> io::Result<Option<usize>> {
        let mut skipped = 0;
        while self.skips {
            let mut buffer = [0; 8 << 10];
            let n = self.more(stream, &mut buffer)?;
            if n == 0 {
                return Ok(Some(0));
            }
            self.bytes.extend_from_slice(&buffer[..n]);
            self.skip();
            // Who sends without end must not keep the clock from being looked at.
            skipped += n;
            if skipped > LINE {
                return Err(ErrorKind::Interrupted.into());
            }
        }
        loop {
            let end = self.bytes[self.seen..].iter().position(|b| *b == b'\n');
            // The end stays unseen, so that it is found again when the line is not taken.
            self.seen = end.map_or(self.bytes.len(), |i| self.seen + i);
            let whole = end.map(|_| self.seen + 1 - self.start);
            // A \r at the end of what is there may belong to the end of the line.
            if bare(&self.left()[..whole.unwrap_or(self.left().len())]).len() > LINE {
                return Ok(None);
            }
            if whole.is_some() {
                return Ok(whole);
            }
            let mut buffer = [0; 8 << 10];
            match self.more(stream, &mut buffer)? {
                // Here a \r is no end.
                0 => return Ok(Some(self.left().len()).filter(|n| *n <= LINE)),
                n => self.bytes.extend_from_slice(&buffer[..n]),
            }
        }
    }
}

pub struct Listener {
    socket: TcpListener,
    closed: AtomicBool,
    /// What `wait` found: a connection, or an error for the next `accept`
    next: Mutex<Option<io::Result<TcpStream>>>,
}

impl Thing for Listener {
    fn close(&self) {
        self.closed.store(true, SeqCst);
        lock(&self.next).take();
    }
}

pub struct Udp {
    /// Made by the first `send_to`, when it is known if it is IPv4 or IPv6, or from the start by `listen_udp`
    socket: OnceLock<UdpSocket>,
    /// Takes packets from everybody. Otherwise only from those that something was sent to: this is a client, and nobody allowed it to listen.
    listens: bool,
    closed: AtomicBool,
    inbox: Mutex<Inbox>,
    peers: Mutex<Peers>,
}

#[derive(Default)]
struct Inbox {
    /// What `wait` found: a packet, or an error for the next `receive`
    next: Option<io::Result<(SocketAddr, Vec<u8>)>>,
    buffer: Vec<u8>,
}

/// Who may answer and be answered. Who was silent longest is forgotten first.
#[derive(Default)]
struct Peers {
    /// With the turn in which it was heard last
    known: HashMap<(IpAddr, u16), (SocketAddr, u64)>,
    order: BTreeMap<u64, (IpAddr, u16)>,
    turn: u64,
}

impl Peers {
    fn key(address: &SocketAddr) -> (IpAddr, u16) {
        (address.ip().to_canonical(), address.port())
    }
    fn add(&mut self, address: SocketAddr) {
        let key = Peers::key(&address);
        self.turn += 1;
        if let Some((_, before)) = self.known.insert(key, (address, self.turn)) {
            self.order.remove(&before);
        }
        self.order.insert(self.turn, key);
        if self.order.len() > PEERS {
            self.order.pop_first().map(|(_, old)| self.known.remove(&old));
        }
    }
}

impl Udp {
    fn new(socket: Option<UdpSocket>) -> Udp {
        let listens = socket.is_some();
        let kept = OnceLock::new();
        if let Some(socket) = socket {
            let _ = kept.set(socket);
        }
        Udp { socket: kept, listens, closed: AtomicBool::new(false), inbox: Mutex::default(), peers: Mutex::default() }
    }
    fn socket(&self) -> Result<&UdpSocket, Error> {
        self.socket.get().ok_or_else(|| network("nothing was sent from this Udp yet, so it has no port and nobody can answer".into()))
    }
}

impl Thing for Udp {
    fn close(&self) {
        self.closed.store(true, SeqCst);
    }
}

/// The addresses of names, for a while. The permission does not come from here: each call asks for it.
#[derive(Default)]
pub struct Names(HashMap<String, (Instant, Vec<SocketAddr>)>);

impl Names {
    fn get(&self, name: &str, port: u16, now: Instant) -> Option<Vec<SocketAddr>> {
        let (since, all) = self.0.get(name)?;
        let fresh = now.saturating_duration_since(*since) < FRESH;
        fresh.then(|| all.iter().map(|a| SocketAddr::new(a.ip(), port)).collect())
    }
    fn put(&mut self, name: &str, all: &[SocketAddr], now: Instant) {
        if self.0.len() >= NAMES {
            self.0.retain(|_, (since, _)| now.saturating_duration_since(*since) < FRESH);
        }
        if self.0.len() >= NAMES {
            self.0.clear();
        }
        self.0.insert(name.into(), (now, all.to_vec()));
    }
}

fn show(address: SocketAddr) -> String {
    SocketAddr::new(address.ip().to_canonical(), address.port()).to_string()
}

// ---- waiting ----

#[derive(Clone, Copy, PartialEq)]
enum For {
    Input,
    Output,
}

/// Waits until there is something to do, or this long, and says if there is. Too early is no harm: the caller tries again.
fn pause(socket: &impl Raw, what: For, time: Duration) -> bool {
    pause_any(&mut [look_for(socket, what)], time)
}
#[cfg(unix)]
fn look_for(socket: &impl Raw, what: For) -> libc::pollfd {
    libc::pollfd { fd: socket.as_raw_fd(), events: if what == For::Input { libc::POLLIN } else { libc::POLLOUT }, revents: 0 }
}
#[cfg(windows)]
fn look_for(socket: &impl Raw, what: For) -> windows_sys::Win32::Networking::WinSock::WSAPOLLFD {
    use windows_sys::Win32::Networking::WinSock::{POLLRDNORM, POLLWRNORM, WSAPOLLFD};
    WSAPOLLFD { fd: socket.as_raw_socket() as _, events: if what == For::Input { POLLRDNORM } else { POLLWRNORM }, revents: 0 }
}
/// The same for many sockets, which the caller keeps open: until one of them has something to do.
#[cfg(unix)]
fn pause_any(all: &mut [libc::pollfd], time: Duration) -> bool {
    let millis = time.as_micros().div_ceil(1000) as libc::c_int;
    // SAFETY: the sockets are borrowed and so open, and only these structs are written. An error only makes the pause shorter.
    let found = unsafe { libc::poll(all.as_mut_ptr(), all.len() as _, millis) };
    if found < 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    found > 0
}
#[cfg(windows)]
fn pause_any(all: &mut [windows_sys::Win32::Networking::WinSock::WSAPOLLFD], time: Duration) -> bool {
    let millis = time.as_micros().div_ceil(1000) as i32;
    // SAFETY: the sockets are borrowed and so open, and only these structs are written. An error only makes the pause shorter.
    let found = unsafe { windows_sys::Win32::Networking::WinSock::WSAPoll(all.as_mut_ptr(), all.len() as _, millis) };
    if found < 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    found > 0
}
#[cfg(unix)]
use std::os::fd::AsRawFd as Raw;
#[cfg(windows)]
use std::os::windows::io::AsRawSocket as Raw;

/// One socket and what a wait for it needs.
struct Wait<'a, S> {
    kind: &'static str,
    socket: &'a S,
    closed: &'a AtomicBool,
    what: For,
}

impl<S: Raw> Wait<'_, S> {
    fn check(&self) -> Result<(), Error> {
        match self.closed.load(SeqCst) {
            true => Err(Kind::of(self.kind).map_or_else(wrong, Kind::closed)),
            false => Ok(()),
        }
    }
}

impl LocalHost {
    /// How long the next piece of a wait may be, or the error that ends it: the time is over, the run was stopped, or another item of
    /// `par_map` failed. Everything that waits asks here.
    fn piece(&self) -> Result<Duration, Error> {
        if tanda_core::host::given_up() {
            return Err(crate::stopped());
        }
        Ok(self.left()?.map_or(PIECE, |left| left.min(PIECE)))
    }

    /// Tries until it works or fails. None when `end` came first.
    fn until<S: Raw, T>(
        &self,
        wait: &Wait<S>,
        end: Option<Instant>,
        mut step: impl FnMut() -> io::Result<T>,
    ) -> Result<Option<io::Result<T>>, Error> {
        loop {
            wait.check()?;
            let result = step();
            let again = match result.as_ref().map_err(|e| e.kind()) {
                Err(ErrorKind::Interrupted) => true,
                Err(ErrorKind::WouldBlock) => false,
                _ => {
                    // Closing it is what ended the wait.
                    wait.check()?;
                    return Ok(Some(result));
                }
            };
            let mut time = self.piece()?;
            if let Some(end) = end {
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Ok(None);
                }
                time = time.min(left);
            }
            if !again {
                pause(wait.socket, wait.what, time);
            }
        }
    }

    /// The same without an end of its own
    fn always<S: Raw, T>(&self, wait: &Wait<S>, step: impl FnMut() -> io::Result<T>) -> Result<io::Result<T>, Error> {
        self.until(wait, None, step)?.ok_or_else(wrong)
    }

    /// A short sleep in a wait for something that is no socket
    fn nap<S: Raw>(&self, wait: &Wait<S>) -> Result<(), Error> {
        wait.check()?;
        std::thread::sleep(self.piece()?.min(Duration::from_millis(25)));
        Ok(())
    }

    /// The search for a name may take long and cannot be interrupted, so it has a thread that is left alone when the run ends before it, or
    /// when `check` fails. It ends by itself, and reaches nobody but those who know names.
    fn aside<T: Send + 'static>(
        &self,
        check: impl Fn() -> Result<(), Error>,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, Error> {
        let (send, wait) = mpsc::channel();
        let thread = std::thread::Builder::new().spawn(move || send.send(work()));
        thread.map_err(|e| network(format!("cannot start a thread to reach the network: {}", reason(&e))))?;
        loop {
            check()?;
            match wait.recv_timeout(self.piece()?) {
                Ok(out) => return Ok(out),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(network("the search for an address broke off".into())),
            }
        }
    }

    fn thing<T: Thing>(&self, args: &[Value]) -> Result<Arc<T>, Error> {
        args.first().and_then(|value| self.open.get::<T>(value)).ok_or_else(wrong)?
    }

    /// Is this host and port allowed and declared? `shown` is how a message names it.
    pub fn may_reach(&self, host: &str, port: u16, shown: &str) -> Result<(), Error> {
        let declared = self.declared();
        if !self.allowed.net.has(|r| r.allows(host, port)) {
            let error = not_allowed(format!("cannot reach {shown}: the user has not allowed it"), Effect::Net, shown);
            return Err(self.note(declared.net.names(|r| r.allows(host, port)), error));
        }
        match declared.net.has(|r| r.allows(host, port)) {
            true => Ok(()),
            false => Err(undeclared(Effect::Net, shown, &declared.net)),
        }
    }

    /// The checks of an address that something is sent to, all before the first look for its name.
    fn target(&self, text: &str, what: &str) -> Result<Target, Error> {
        let target = Target::parse(text)?;
        self.may_reach(&target.host.to_string(), target.port, &target.to_string())?;
        if self.options.plan {
            return Err(refused(format!(
                "cannot {what} {target}: this is only a plan, and what the other side does cannot be known without it"
            )));
        }
        self.piece()?;
        self.traced(|seen| &mut seen.reached, || target.to_string());
        Ok(target)
    }

    /// Where a program may listen: the place that it names, when that is allowed and declared.
    pub(crate) fn spot(&self, text: &str) -> Result<Local, Error> {
        let place = Local::parse(text).ok_or_else(|| {
            network(format!("cannot listen on {text:?}: write a port, as in \"8080\", or an address and a port, as in \"0.0.0.0:8080\" for all who reach this computer"))
        })?;
        let declared = self.declared();
        if !self.allowed.listen.has(|l| l.covers(&place)) {
            let error = not_allowed(format!("cannot listen on {place}: the user has not allowed it"), Effect::Listen, &place.to_string());
            return Err(self.note(declared.listen.names(|l| l.covers(&place)), error));
        }
        if !declared.listen.has(|l| l.covers(&place)) {
            return Err(undeclared(Effect::Listen, &place.to_string(), &declared.listen));
        }
        drop(declared);
        if self.options.plan {
            return Err(refused(format!("cannot listen on {place}: this is only a plan, and who comes cannot be known without it")));
        }
        self.piece()?;
        Ok(place)
    }

    // ---- TCP ----

    pub fn connect(&self, text: &str) -> Result<Value, Error> {
        let target = self.target(text, "connect to")?;
        let shown = target.to_string();
        let cannot = |why| network(format!("cannot connect to {shown}: {why}"));
        let all = match target.known() {
            Some(address) => vec![address],
            None => self.aside(|| Ok(()), move || target.addresses())?.map_err(cannot)?,
        };
        let stream = self.dial(all)?.map_err(cannot)?;
        self.keep("Tcp", self.tcp_of(stream)?)
    }

    /// The first of these addresses that answers. One that does not is not given up, but after `NEXT` the next one is tried as well. No
    /// thread waits here, so all that is left ends with this call: who was slower, and everything when the run is stopped.
    pub(crate) fn dial(&self, all: Vec<SocketAddr>) -> Result<Result<TcpStream, String>, Error> {
        let begun = Instant::now();
        let (mut next, end) = (begun, begun + REACH);
        let (mut rest, mut open, mut why) = (all.into_iter(), Vec::<TcpStream>::new(), Why::default());
        let mut failed = |e: io::Error| why.add(&e, begun.elapsed());
        loop {
            let now = Instant::now();
            if now >= end {
                break;
            }
            if now >= next {
                if let Some(address) = rest.next() {
                    match begin(address) {
                        Ok(stream) => {
                            open.push(stream);
                            next = now + NEXT;
                        }
                        Err(e) => {
                            failed(e);
                            continue;
                        }
                    }
                }
            }
            if open.is_empty() {
                break;
            }
            let mut time = self.piece()?.min(end - now);
            let mut i = 0;
            while i < open.len() {
                match answered(&open[i]) {
                    Ok(true) => return Ok(Ok(open.swap_remove(i))),
                    Ok(false) => i += 1,
                    Err(e) => {
                        failed(e);
                        open.remove(i);
                        next = now;
                    }
                }
            }
            if rest.len() > 0 {
                time = time.min(next.saturating_duration_since(Instant::now()));
            }
            if open.len() > 1 {
                time = time.min(Duration::from_millis(5));
            }
            if let Some(first) = open.first() {
                pause(first, For::Output, time);
            }
        }
        Ok(Err(why.text(begun.elapsed())))
    }

    fn tcp_of(&self, stream: TcpStream) -> Result<Tcp, Error> {
        Tcp::new(stream, &self.leaving).map_err(|e| network(format!("the connection cannot be used: {}", reason(&e))))
    }

    pub fn listen(&self, text: &str) -> Result<Value, Error> {
        let place = self.spot(text)?;
        let socket = bind_tcp((place.ip, place.port).into()).and_then(|s| s.set_nonblocking(true).map(|()| s));
        let socket = socket.map_err(|e| cannot_listen(place, e))?;
        self.keep("Listener", Listener { socket, closed: AtomicBool::new(false), next: Mutex::default() })
    }

    /// See `Host::wait_any`. What is closed or no connection is left out.
    pub fn any(&self, open: &[Value], longest: Duration) {
        let connections: Vec<Arc<Tcp>> = open.iter().filter_map(|value| self.open.get(value)?.ok()).collect();
        let listeners: Vec<Arc<Listener>> = open.iter().filter_map(|value| self.open.get(value)?.ok()).collect();
        let mut all: Vec<_> = connections.iter().map(|tcp| look_for(&*tcp.stream, For::Input)).collect();
        all.extend(listeners.iter().map(|listener| look_for(&listener.socket, For::Input)));
        match all.is_empty() {
            true => std::thread::sleep(longest.min(Duration::from_millis(1))),
            false => drop(pause_any(&mut all, longest)),
        }
    }

    /// See `Host::readable`. What is closed or no connection counts as readable: reading it says what it is.
    pub fn which_readable(&self, open: &[Value]) -> Vec<bool> {
        let connections: Vec<Option<Arc<Tcp>>> = open.iter().map(|value| self.open.get(value)?.ok()).collect();
        let mut ready: Vec<bool> = connections
            .iter()
            .map(|tcp| {
                tcp.as_ref().is_none_or(|tcp| {
                    let input = lock(&tcp.input);
                    !input.left().is_empty() || input.error.is_some() || input.over
                })
            })
            .collect();
        let mut all: Vec<_> = connections.iter().flatten().map(|tcp| look_for(&*tcp.stream, For::Input)).collect();
        if !all.is_empty() && pause_any(&mut all, Duration::ZERO) {
            let mut found = all.iter().map(|one| one.revents != 0);
            for (ready, tcp) in ready.iter_mut().zip(&connections) {
                if tcp.is_some() {
                    *ready |= found.next() == Some(true);
                }
            }
        }
        ready
    }

    /// See `Host::write_now`. While another thread writes, nothing is taken.
    pub fn write_some(&self, open: &Value, bytes: &[u8]) -> Result<usize, Error> {
        let tcp = self.thing::<Tcp>(std::slice::from_ref(open))?;
        let wait = Wait { kind: "Tcp", socket: &*tcp.stream, closed: &tcp.closed, what: For::Output };
        {
            let mut writes = lock(&tcp.writes);
            if writes.busy {
                return Ok(0);
            }
            writes.busy = true;
        }
        let _mine = Turn(&tcp);
        wait.check()?;
        self.left()?;
        let mut done = 0;
        while done < bytes.len() {
            match (&*tcp.stream).write(&bytes[done..bytes.len().min(done + SEND)]) {
                Ok(0) => return Err(broken(ErrorKind::WriteZero.into())),
                Ok(n) => done += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => return Err(broken(e)),
            }
        }
        Ok(done)
    }

    /// See `Host::read_now`.
    pub fn read_some(&self, open: &Value, max: usize) -> Result<Option<Vec<u8>>, Error> {
        let tcp = self.thing::<Tcp>(std::slice::from_ref(open))?;
        let wait = Wait { kind: "Tcp", socket: &*tcp.stream, closed: &tcp.closed, what: For::Input };
        wait.check()?;
        self.left()?;
        let mut input = lock(&tcp.input);
        input.skips = false;
        let there = input.left().len().min(max);
        if there > 0 {
            return Ok(Some(input.take(there)));
        }
        SCRATCH.with_borrow_mut(|buffer| {
            buffer.resize(CHUNK, 0);
            match input.more(&tcp.stream, &mut buffer[..max.min(CHUNK)]) {
                Ok(n) => Ok(Some(buffer[..n].to_vec())),
                Err(e) if nothing(&e) => Ok(None),
                Err(e) => Err(broken(e)),
            }
        })
    }

    pub fn tcp(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        let tcp = self.thing::<Tcp>(args)?;
        let wait = Wait { kind: "Tcp", socket: &*tcp.stream, closed: &tcp.closed, what: For::Input };
        match name {
            "tcp.read" => {
                let Some(Value::Int(max)) = args.get(1) else { return Err(wrong()) };
                let max = usize::try_from(*max).ok().filter(|n| *n > 0);
                let max =
                    max.ok_or_else(|| Error::new("R001", "read takes how many bytes to read at most, and that is 1 or more"))?.min(CHUNK);
                let read = self.always(&wait, || {
                    let mut input = lock(&tcp.input);
                    // What comes now goes to the program, also when it is the rest of a line that was too long.
                    input.skips = false;
                    let there = input.left().len().min(max);
                    if there > 0 {
                        return Ok(input.take(there));
                    }
                    // One place for all reads of a thread: to clear 64 KiB for each cost more than the rest of a small request. What
                    // the program gets is as long as what came.
                    SCRATCH.with_borrow_mut(|buffer| {
                        buffer.resize(CHUNK, 0);
                        let n = input.more(&tcp.stream, &mut buffer[..max])?;
                        Ok(buffer[..n].to_vec())
                    })
                })?;
                Ok(Value::Bytes(Arc::new(read.map_err(broken)?)))
            }
            "tcp.read_line" => {
                let line = self.always(&wait, || {
                    let mut input = lock(&tcp.input);
                    let end = input.line(&tcp.stream).inspect_err(|e| {
                        // Half a line is no line.
                        if !nothing(e) {
                            let half = input.left().len();
                            input.pass(half);
                        }
                    })?;
                    if end.is_none() {
                        input.skip();
                    }
                    Ok(end.map(|end| input.take(end)))
                })?;
                let line = line.map_err(broken)?;
                let long = || network(format!("the other side sent more than {} MB without the end of a line", LINE >> 20));
                let mut line = line.ok_or_else(long)?;
                if line.is_empty() {
                    return Ok(Value::None);
                }
                if line.last() == Some(&b'\n') {
                    line.truncate(bare(&line).len());
                }
                let line = String::from_utf8(line).map_err(|_| Error::new("R004", "the line is not text in UTF-8: read gives bytes"))?;
                Ok(Value::some(Value::str(line)))
            }
            "tcp.wait" => {
                let mut one = [0];
                self.ready(&wait, args, || {
                    let mut input = lock(&tcp.input);
                    if input.left().is_empty() && input.error.is_none() && !input.over {
                        match tcp.stream.peek(&mut one) {
                            Err(e) if nothing(&e) => return Err(e),
                            other => input.error = other.err(),
                        }
                    }
                    Ok(())
                })
            }
            "tcp.wait_line" => self.ready(&wait, args, || {
                let mut input = lock(&tcp.input);
                // An error is for the next read, as in `wait`.
                if input.error.is_none() {
                    match input.line(&tcp.stream) {
                        Err(e) if nothing(&e) => return Err(e),
                        other => input.error = other.err(),
                    }
                }
                Ok(())
            }),
            _ => {
                let mut data = bytes(args, 1)?;
                let wait = Wait { what: For::Output, ..wait };
                let mut writes = lock(&tcp.writes);
                writes.waiting += 1;
                while writes.busy {
                    wait.check()?;
                    writes = tcp.turn.wait_timeout(writes, self.piece()?).map_or_else(|e| e.into_inner().0, |(writes, _)| writes);
                }
                writes.waiting -= 1;
                writes.busy = true;
                drop(writes);
                let _mine = Turn(&tcp);
                wait.check()?;
                while !data.is_empty() {
                    self.piece()?;
                    match self.always(&wait, || (&*tcp.stream).write(&data[..data.len().min(SEND)]))? {
                        Ok(0) => return Err(broken(ErrorKind::WriteZero.into())),
                        Ok(n) => data = &data[n..],
                        Err(e) => return Err(broken(e)),
                    }
                }
                Ok(Value::Unit)
            }
        }
    }

    /// `x.wait(seconds)`: is there something, before this time is over? An error is something too, and `step` keeps it for whoever asks next:
    /// after true, the next `read`, `accept` or `receive` does not wait.
    fn ready<S: Raw>(&self, wait: &Wait<S>, args: &[Value], step: impl FnMut() -> io::Result<()>) -> Result<Value, Error> {
        let end = crate::until(args, 1)?;
        Ok(Value::Bool(self.until(wait, end, step)?.is_some()))
    }

    pub fn listener(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        let listener = self.thing::<Listener>(args)?;
        let wait = Wait { kind: "Listener", socket: &listener.socket, closed: &listener.closed, what: For::Input };
        let accept = || {
            let mut last = None;
            for _ in 0..SKIP {
                match listener.socket.accept() {
                    // Another one may be behind it.
                    Err(e) if is_of_one(&e) => last = Some(e),
                    other => return other.map(|(stream, _)| stream),
                }
            }
            Err(last.unwrap_or_else(|| ErrorKind::Interrupted.into()))
        };
        match name {
            "listener.accept" => {
                let mut end = None;
                loop {
                    // Without room nobody is taken from the queue of the system, where the others wait.
                    let came = self.always(&wait, || match self.open.room() {
                        Some(room) => {
                            let next = lock(&listener.next).take();
                            next.unwrap_or_else(accept).map(|stream| Some((room, stream)))
                        }
                        None if lock(&listener.next).is_some() || pause(wait.socket, wait.what, Duration::ZERO) => Ok(None),
                        None => Err(ErrorKind::WouldBlock.into()),
                    })?;
                    let end = *end.get_or_insert_with(|| Instant::now() + FULL);
                    let why = match came {
                        Ok(Some((room, stream))) => return self.kept(room.fill("Tcp", self.tcp_of(stream)?)),
                        Ok(None) if Instant::now() < end => {
                            self.nap(&wait)?;
                            continue;
                        }
                        Ok(None) => format!("{} things are open at once, and close() ends one", crate::MAX_OPEN),
                        Err(e) => reason(&e),
                    };
                    while Instant::now() < end {
                        self.nap(&wait)?;
                    }
                    return Err(network(format!("cannot accept a connection: {why}")));
                }
            }
            "listener.wait" => self.ready(&wait, args, || {
                let mut next = lock(&listener.next);
                if next.is_none() {
                    match accept() {
                        Err(e) if nothing(&e) => return Err(e),
                        other => *next = Some(other),
                    }
                }
                Ok(())
            }),
            _ => port(listener.socket.local_addr()),
        }
    }

    // ---- UDP ----

    pub fn udp(&self) -> Result<Value, Error> {
        if self.options.plan {
            return Err(refused("cannot use UDP: this is only a plan, and what the other side does cannot be known without it".into()));
        }
        self.keep("Udp", Udp::new(None))
    }

    pub fn listen_udp(&self, text: &str) -> Result<Value, Error> {
        let place = self.spot(text)?;
        let socket = bind_udp((place.ip, place.port).into()).and_then(|s| s.set_nonblocking(true).map(|()| s));
        self.keep("Udp", Udp::new(Some(socket.map_err(|e| cannot_listen(place, e))?)))
    }

    pub fn packets(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        let udp = self.thing::<Udp>(args)?;
        if name == "udp.send_to" {
            let data = bytes(args, 2)?;
            let target = self.target(crate::text(args, 1)?, "send to")?;
            let shown = target.to_string();
            let all = self.places(target, &udp)?.map_err(|why| network(format!("cannot send to {shown}: {why}")))?;
            if udp.socket.get().is_none() {
                let socket = UdpSocket::bind((own_address(&all), 0)).and_then(|s| s.set_nonblocking(true).map(|()| s));
                // Another thread may have been first, and its socket is used then.
                let _ = udp.socket.set(socket.map_err(|e| network(format!("cannot use UDP: {}", reason(&e))))?);
            }
            let own = udp.socket()?.local_addr().map_err(|e| network(format!("cannot use UDP: {}", reason(&e))))?.ip();
            let to = pick(own, &all).map_err(|why| network(format!("cannot send to {shown}: this Udp {why}")))?;
            lock(&udp.peers).add(to);
            return self.send(&udp, to, data);
        }
        if name == "udp.reply" {
            let (to, data) = (crate::text(args, 1)?, bytes(args, 2)?);
            let known = to.parse().ok().and_then(|a| lock(&udp.peers).known.get(&Peers::key(&a)).map(|(to, _)| *to));
            let to = known.ok_or_else(|| {
                refused(format!("cannot reply to {to:?}: this Udp has received nothing from there; send_to sends to others"))
            })?;
            return self.send(&udp, to, data);
        }
        let socket = udp.socket()?;
        let wait = Wait { kind: "Udp", socket, closed: &udp.closed, what: For::Input };
        let take = |inbox: &mut Inbox| -> io::Result<(SocketAddr, Vec<u8>)> {
            if let Some(next) = inbox.next.take() {
                return next;
            }
            inbox.buffer.resize(CHUNK, 0);
            for _ in 0..SKIP {
                let (n, from) = match socket.recv_from(&mut inbox.buffer) {
                    // Windows says here that nobody took a packet that was sent before.
                    Err(e) if e.kind() == ErrorKind::ConnectionReset => continue,
                    other => other?,
                };
                let mut peers = lock(&udp.peers);
                // One of a stranger is dropped, and a good one may be behind it.
                if udp.listens || peers.known.contains_key(&Peers::key(&from)) {
                    peers.add(from);
                    return Ok((from, inbox.buffer[..n].to_vec()));
                }
            }
            Err(ErrorKind::Interrupted.into())
        };
        match name {
            "udp.receive" => {
                let packet = self.always(&wait, || take(&mut lock(&udp.inbox)))?;
                let (from, data) = packet.map_err(|e| network(format!("cannot receive: {}", reason(&e))))?;
                Ok(Value::Tuple(Arc::new(vec![Value::str(show(from)), Value::Bytes(Arc::new(data))])))
            }
            "udp.wait" => self.ready(&wait, args, || {
                let mut inbox = lock(&udp.inbox);
                match take(&mut inbox) {
                    Err(e) if nothing(&e) => return Err(e),
                    other => inbox.next = Some(other),
                }
                Ok(())
            }),
            _ => port(socket.local_addr()),
        }
    }

    /// Where a packet to this target may go. Many packets go to the same one, so its name is not looked up for each.
    fn places(&self, target: Target, udp: &Udp) -> Result<Result<Vec<SocketAddr>, String>, Error> {
        if let Some(address) = target.known() {
            return Ok(Ok(vec![address]));
        }
        let name = target.host.to_string();
        if let Some(all) = lock(&self.names).get(&name, target.port, Instant::now()) {
            return Ok(Ok(all));
        }
        let closed = || match udp.closed.load(SeqCst) {
            true => Err(Kind::of("Udp").map_or_else(wrong, Kind::closed)),
            false => Ok(()),
        };
        let all = self.aside(closed, move || target.addresses())?;
        if let Ok(all) = &all {
            lock(&self.names).put(&name, all, Instant::now());
        }
        Ok(all)
    }

    fn send(&self, udp: &Udp, to: SocketAddr, data: &[u8]) -> Result<Value, Error> {
        if data.len() > PACKET {
            return Err(network(format!("a packet of UDP has at most {PACKET} bytes, and this one {}", data.len())));
        }
        let socket = udp.socket()?;
        let wait = Wait { kind: "Udp", socket, closed: &udp.closed, what: For::Output };
        let sent = self.always(&wait, || match socket.send_to(data, to) {
            // About an earlier packet, as in `receive`
            Err(e) if e.kind() == ErrorKind::ConnectionReset => Err(ErrorKind::Interrupted.into()),
            other => other,
        })?;
        sent.map(|_| Value::Unit).map_err(|e| network(format!("cannot send to {}: {}", show(to), reason(&e))))
    }
}

/// Where a Udp gets its port when it sends to one of these first. A packet to this computer opens no port to others, so no firewall asks.
/// Most servers have IPv4, so that comes first.
fn own_address(all: &[SocketAddr]) -> IpAddr {
    match all.iter().map(|a| a.ip().to_canonical()).min_by_key(|ip| !ip.is_ipv4()) {
        Some(IpAddr::V6(ip)) if ip.is_loopback() => Ipv6Addr::LOCALHOST.into(),
        Some(IpAddr::V6(_)) => Ipv6Addr::UNSPECIFIED.into(),
        Some(IpAddr::V4(ip)) if !ip.is_loopback() => Ipv4Addr::UNSPECIFIED.into(),
        _ => Ipv4Addr::LOCALHOST.into(),
    }
}

/// The address that a Udp with this one of its own can send to. One packet goes to one address, and nobody says if it came.
fn pick(own: IpAddr, all: &[SocketAddr]) -> Result<SocketAddr, String> {
    let mut same = all.iter().map(|a| SocketAddr::new(a.ip().to_canonical(), a.port())).filter(|a| a.is_ipv4() == own.is_ipv4()).peekable();
    if same.peek().is_none() {
        let (own, other) = if own.is_ipv4() { ("IPv4", "IPv6") } else { ("IPv6", "IPv4") };
        return Err(format!("uses {own}, and that address is {other}"));
    }
    let to = same.find(|a| !own.is_loopback() || a.ip().is_loopback());
    to.ok_or_else(|| "only reaches this computer, because it began here: use another one for others".into())
}

/// A line without its end
fn bare(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Does this error of `accept` belong to the one connection that came? It is gone then, and the next one may be fine. Linux gives errors of
/// the network here too.
fn is_of_one(e: &io::Error) -> bool {
    let kinds = [ErrorKind::ConnectionAborted, ErrorKind::ConnectionReset];
    #[cfg(target_os = "linux")]
    let network = {
        use libc::*;
        let codes = [ENETDOWN, EPROTO, ENOPROTOOPT, EHOSTDOWN, ENONET, EHOSTUNREACH, EOPNOTSUPP, ENETUNREACH, EPERM];
        e.raw_os_error().is_some_and(|code| codes.contains(&code))
    };
    #[cfg(not(target_os = "linux"))]
    let network = false;
    kinds.contains(&e.kind()) || network
}

#[cfg(unix)]
fn bind_tcp(address: SocketAddr) -> io::Result<TcpListener> {
    TcpListener::bind(address)
}
#[cfg(unix)]
fn bind_udp(address: SocketAddr) -> io::Result<UdpSocket> {
    UdpSocket::bind(address)
}
#[cfg(windows)]
fn bind_tcp(address: SocketAddr) -> io::Result<TcpListener> {
    let socket = alone(address, socket2::Type::STREAM)?;
    socket.listen(128)?;
    Ok(socket.into())
}
#[cfg(windows)]
fn bind_udp(address: SocketAddr) -> io::Result<UdpSocket> {
    alone(address, socket2::Type::DGRAM).map(Into::into)
}
/// On Windows another program may take over a port that is in use, unless the first one forbids it. The system does not always allow that,
/// for example while connections of an earlier listener are still open, and then it is a port as usual.
#[cfg(windows)]
fn alone(address: SocketAddr, kind: socket2::Type) -> io::Result<socket2::Socket> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{setsockopt, SOL_SOCKET, SO_EXCLUSIVEADDRUSE};
    let bound = |only: bool| {
        let socket = socket2::Socket::new(socket2::Domain::for_address(address), kind, None)?;
        let yes = 1i32;
        // SAFETY: the socket is open, and the pointer is to four bytes that live longer than the call.
        if only && unsafe { setsockopt(socket.as_raw_socket() as usize, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (&raw const yes).cast(), 4) } != 0
        {
            return Err(io::Error::last_os_error());
        }
        socket.bind(&address.into())?;
        Ok(socket)
    };
    bound(true).or_else(|_| bound(false))
}

/// Why none of the addresses of a name could be reached
#[derive(Default)]
struct Why {
    said: Option<String>,
    /// The system gave up before we did, after this time.
    silent: Option<Duration>,
}

impl Why {
    fn add(&mut self, e: &io::Error, after: Duration) {
        match e.kind() {
            ErrorKind::ConnectionRefused => self.said = Some("the connection was refused, nothing answers there".into()),
            ErrorKind::TimedOut => self.silent = Some(after),
            _ => self.said = Some(reason(e)),
        }
    }
    /// An address that said something tells more than one that is silent.
    fn text(self, tried: Duration) -> String {
        match (self.said, self.silent.filter(|_| tried < REACH)) {
            (Some(said), _) => said,
            (None, Some(after)) => {
                let seconds = after.as_secs_f64().round();
                format!("nobody answered, and the system gave up after {seconds} second{}", if seconds == 1.0 { "" } else { "s" })
            }
            (None, None) => format!("nobody answered within {} seconds", REACH.as_secs()),
        }
    }
}

/// Begins to connect and does not wait for the answer.
fn begin(address: SocketAddr) -> io::Result<TcpStream> {
    let socket = socket2::Socket::new(socket2::Domain::for_address(address), socket2::Type::STREAM, None)?;
    socket.set_nonblocking(true)?;
    match socket.connect(&address.into()) {
        Err(e) if e.kind() == ErrorKind::WouldBlock || begins(&e) => Ok(socket.into()),
        other => other.map(|()| socket.into()),
    }
}
#[cfg(unix)]
fn begins(e: &io::Error) -> bool {
    e.raw_os_error() == Some(libc::EINPROGRESS)
}
#[cfg(windows)]
fn begins(_: &io::Error) -> bool {
    false
}

/// Is the connection there?
fn answered(stream: &TcpStream) -> io::Result<bool> {
    let error = || stream.take_error()?.map_or(Ok(()), Err);
    error()?;
    if !pause(stream, For::Output, Duration::ZERO) {
        return Ok(false);
    }
    error()?;
    stream.peer_addr().map(|_| true)
}

fn port(address: io::Result<SocketAddr>) -> Result<Value, Error> {
    address.map(|a| Value::Int(a.port().into())).map_err(|e| network(format!("the port cannot be found out: {}", reason(&e))))
}

fn bytes(args: &[Value], at: usize) -> Result<&[u8], Error> {
    match args.get(at) {
        Some(Value::Str(text)) => Ok(text.as_bytes()),
        Some(Value::Bytes(bytes)) => Ok(bytes),
        _ => Err(wrong()),
    }
}

pub const NO_NAME: &str = "there is no computer with this name, or it cannot be found";

/// Always the same words, as `store::reason` has them for files: those of the system come in the language of the computer.
pub fn reason(e: &io::Error) -> String {
    #[cfg(windows)]
    const FULL: [i32; 2] = [10024, 10055];
    #[cfg(unix)]
    const FULL: [i32; 3] = [libc::EMFILE, libc::ENFILE, libc::ENOBUFS];
    match e.kind() {
        ErrorKind::HostUnreachable => "there is no way to that computer".into(),
        ErrorKind::NetworkUnreachable => "there is no way to that network".into(),
        ErrorKind::NetworkDown => "the network is down".into(),
        ErrorKind::AddrInUse => "the system has no free port for it".into(),
        ErrorKind::AddrNotAvailable => "this computer has no address for it".into(),
        ErrorKind::ConnectionRefused => "nothing answers there".into(),
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof => {
            "the other side has closed the connection".into()
        }
        ErrorKind::NotConnected => "there is no connection any more".into(),
        ErrorKind::TimedOut => "the other side did not answer in time".into(),
        ErrorKind::PermissionDenied => store::reason(e),
        _ => match e.raw_os_error() {
            Some(code) if FULL.contains(&code) => "the system has too many files and connections open".into(),
            Some(code) => format!("the system says error {code}"),
            None => e.to_string(),
        },
    }
}

fn broken(e: io::Error) -> Error {
    network(match e.kind() {
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe | ErrorKind::WriteZero => {
            "the other side has closed the connection".into()
        }
        _ => format!("the connection broke: {}", reason(&e)),
    })
}

fn cannot_listen(place: Local, e: io::Error) -> Error {
    let why = match e.kind() {
        ErrorKind::AddrInUse => "another program has this port, or this one has it already".into(),
        ErrorKind::AddrNotAvailable => "this computer does not have this address".into(),
        ErrorKind::PermissionDenied => "the system does not let you use this port".into(),
        _ => reason(&e),
    };
    network(format!("cannot listen on {place}: {why}"))
}

// ---- an address to reach ----

/// `example.com:80`, in the form in which the rules of `net` compare it
#[derive(Debug)]
struct Target {
    host: Host,
    port: u16,
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}:{}", self.host, self.port)
    }
}

impl Target {
    fn parse(text: &str) -> Result<Target, Error> {
        let bad = |why| network(format!("{text:?} {why}: write a host and a port, as in \"example.com:80\""));
        net::remote(text).map(|(host, port)| Target { host, port }).map_err(bad)
    }

    /// Without looking for a name
    fn known(&self) -> Option<SocketAddr> {
        match self.host {
            Host::Ipv4(ip) => Some((ip, self.port).into()),
            Host::Ipv6(ip) => Some((ip, self.port).into()),
            Host::Domain(_) => None,
        }
    }

    fn addresses(&self) -> Result<Vec<SocketAddr>, String> {
        if let Some(address) = self.known() {
            return Ok(vec![address]);
        }
        let found = (&*self.host.to_string(), self.port).to_socket_addrs();
        let all: Vec<SocketAddr> = found.map_err(|_| NO_NAME)?.collect();
        if all.is_empty() {
            return Err("this name has no address".into());
        }
        Ok(self.sorted(all))
    }

    /// The system often names `::1` first for this computer, where `listen("8080")` does not listen.
    fn sorted(&self, mut all: Vec<SocketAddr>) -> Vec<SocketAddr> {
        if matches!(&self.host, Host::Domain(name) if name == "localhost") {
            all.sort_by_key(|a| !a.is_ipv4());
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tanda_core::Host as _;

    fn at(n: u16) -> SocketAddr {
        (Ipv4Addr::LOCALHOST, n).into()
    }

    #[test]
    fn this_computer_is_tried_where_programs_listen_first() {
        let all = || vec![(Ipv6Addr::LOCALHOST, 80).into(), at(80)];
        assert_eq!(Target::parse("LocalHost:80").unwrap().sorted(all())[0], at(80));
        assert_eq!(Target::parse("example.com:80").unwrap().sorted(all()), all(), "the system knows best");
    }

    #[test]
    fn a_name_is_looked_up_once_in_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let options = crate::Options { root: dir.path().into(), net: crate::Allow::All, ..Default::default() };
        let host = LocalHost::new(options).unwrap();
        let may = |scope: &[&str]| tanda_core::Need { effect: Effect::Net, scope: scope.iter().map(|s| s.to_string()).collect() };
        host.declare(&[may(&[])]).unwrap();
        let to = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = to.local_addr().unwrap().port();
        let u = host.udp().unwrap();
        let send = || host.packets("udp.send_to", &[u.clone(), Value::str(format!("game.invalid:{port}")), Value::str("x")]);
        // Nobody can find this name, so what is remembered was used.
        lock(&host.names).put("game.invalid", &[at(1)], Instant::now());
        send().unwrap();
        assert_eq!(to.recv(&mut [0; 9]).unwrap(), 1);
        // The permission is no part of it.
        host.declare(&[may(&["example.com"])]).unwrap();
        assert_eq!(send().unwrap_err().code, "R011");

        let (mut names, now) = (Names::default(), Instant::now());
        names.put("a", &[at(1)], now);
        assert_eq!(names.get("a", 7, now), Some(vec![at(7)]));
        assert_eq!((names.get("a", 7, now + FRESH), names.get("b", 7, now)), (None, None));
        for i in 0..NAMES * 3 {
            names.put(&i.to_string(), &[at(1)], now);
            assert!(names.0.len() <= NAMES && names.get(&i.to_string(), 7, now).is_some());
        }
    }

    #[test]
    fn errors_of_the_system_have_words_of_our_own() {
        for code in (1..200).chain(10_000..10_110) {
            let e = io::Error::from_raw_os_error(code);
            let said = reason(&e);
            // The number is only there when nobody has words for it.
            assert!(!said.contains("os error") && !said.is_empty() && said.is_ascii(), "{code}: {said}");
            assert!(!e.to_string().starts_with(&said), "{code}: {said}");
        }
        #[cfg(unix)]
        for (code, says) in
            [(libc::EHOSTUNREACH, "no way to that computer"), (libc::EMFILE, "too many files"), (libc::EACCES, "permission denied")]
        {
            assert!(reason(&io::Error::from_raw_os_error(code)).contains(says));
        }
        assert_eq!(broken(io::Error::from_raw_os_error(9_999)).to_string(), "R013 the connection broke: the system says error 9999");
    }

    #[test]
    fn a_system_that_gives_up_first_is_told() {
        let after = |tried: u64, all: &[(ErrorKind, u64)]| {
            let mut why = Why::default();
            all.iter().for_each(|(kind, millis)| why.add(&(*kind).into(), Duration::from_millis(*millis)));
            why.text(Duration::from_secs(tried))
        };
        let text = |all: &[(ErrorKind, u64)]| after(29, all);
        use ErrorKind::*;
        assert_eq!(text(&[]), "nobody answered within 30 seconds");
        assert_eq!(text(&[(TimedOut, 21_080)]), "nobody answered, and the system gave up after 21 seconds");
        assert_eq!(text(&[(TimedOut, 700), (TimedOut, 1_200)]), "nobody answered, and the system gave up after 1 second");
        // Another address was still tried when our own time was over.
        assert_eq!(after(30, &[(TimedOut, 21_080)]), "nobody answered within 30 seconds");
        for all in [[(ConnectionRefused, 1), (TimedOut, 21_000)], [(TimedOut, 21_000), (ConnectionRefused, 22_000)]] {
            assert_eq!(text(&all), "the connection was refused, nothing answers there");
        }
    }

    #[test]
    fn who_was_silent_longest_is_forgotten() {
        let mut peers = Peers::default();
        for i in 0..PEERS as u32 * 2 {
            peers.add((Ipv4Addr::from(i + 1), 9).into());
            assert!(i == 0 || peers.known.contains_key(&Peers::key(&at(1))), "forgotten after {i} others, although it still sends");
            peers.add(at(1));
        }
        let knows = |a: SocketAddr| peers.known.contains_key(&Peers::key(&a));
        assert!(knows(at(1)) && knows((Ipv4Addr::from(PEERS as u32 * 2), 9).into()) && !knows((Ipv4Addr::from(1), 9).into()));
        assert_eq!((peers.known.len(), peers.order.len()), (PEERS, PEERS));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_error_of_one_connection_is_not_one_of_the_listener() {
        for code in [libc::EPROTO, libc::ENETDOWN, libc::EHOSTUNREACH, libc::ECONNABORTED] {
            assert!(is_of_one(&io::Error::from_raw_os_error(code)));
        }
        for code in [libc::EMFILE, libc::EAGAIN, libc::EINVAL, libc::EINTR] {
            assert!(!is_of_one(&io::Error::from_raw_os_error(code)));
        }
    }

    #[test]
    fn an_error_that_a_wait_finds_is_for_the_next_accept() {
        let dir = tempfile::tempdir().unwrap();
        let options = crate::Options { root: dir.path().into(), listen: crate::Allow::All, ..Default::default() };
        let host = LocalHost::new(options).unwrap();
        host.declare(&[tanda_core::Need { effect: Effect::Listen, scope: vec![] }]).unwrap();
        let l = host.listen("0").unwrap();
        *lock(&host.open.get::<Listener>(&l).unwrap().unwrap().next) = Some(Err(ErrorKind::OutOfMemory.into()));
        let wait = || host.listener("listener.wait", &[l.clone(), Value::Float(0.0)]).unwrap();
        assert_eq!((wait(), wait()), (Value::Bool(true), Value::Bool(true)));
        assert_eq!(host.listener("listener.accept", std::slice::from_ref(&l)).unwrap_err().code, "R013");
        assert_eq!(wait(), Value::Bool(false));
    }

    #[test]
    fn a_first_packet_to_this_computer_opens_nothing_to_others() {
        let dir = tempfile::tempdir().unwrap();
        let options = crate::Options { root: dir.path().into(), net: crate::Allow::All, ..Default::default() };
        let host = LocalHost::new(options).unwrap();
        host.declare(&[tanda_core::Need { effect: Effect::Net, scope: vec![] }]).unwrap();
        for to in ["127.0.0.1:9", "localhost:9", "[::ffff:127.0.0.1]:9"] {
            let u = host.udp().unwrap();
            host.packets("udp.send_to", &[u.clone(), Value::str(to), Value::str("x")]).unwrap();
            let udp = host.open.get::<Udp>(&u).unwrap().unwrap();
            assert!(udp.socket().unwrap().local_addr().unwrap().ip().is_loopback(), "{to}");
        }
    }

    #[test]
    fn addresses_are_read_strictly() {
        let read = |text: &str| Target::parse(text).map_or_else(|e| e.to_string(), |t| t.to_string());
        for (text, is) in [
            ("Example.COM:80", "example.com:80"),
            ("127.1:80", "127.0.0.1:80"),
            ("0x7f000001:80", "127.0.0.1:80"),
            ("[::1]:65535", "[::1]:65535"),
            ("[0:0::0001]:80", "[::1]:80"),
            ("ñandú.example:80", "xn--and-6ma2c.example:80"),
        ] {
            assert_eq!(read(text), is, "{text}");
        }
        for (text, part) in [
            ("", "has no port"),
            ("localhost", "has no port"),
            ("[::1]", "has no port"),
            ("::1:80", "needs brackets"),
            ("localhost:", "from 1 to 65535"),
            ("localhost:0", "from 1 to 65535"),
            ("localhost:65536", "from 1 to 65535"),
            ("localhost:+80", "from 1 to 65535"),
            ("localhost:-1", "from 1 to 65535"),
            (":80", "is not an address"),
            ("a b:80", "is not an address"),
            ("a/b:80", "is not an address"),
            ("user@host:80", "is not an address"),
            ("*.example.com:80", "is not an address"),
            ("http://localhost:80", "address of a page"),
        ] {
            let e = read(text);
            assert!(e.starts_with("R013 ") && e.contains(part), "{text}: {e}");
        }
    }

    #[test]
    fn lines_come_out_whole() {
        // Nothing comes from the other side here.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        stream.set_nonblocking(true).unwrap();
        let line = |input: &mut Input| {
            let end = input.line(&stream).ok().flatten()?;
            Some(String::from_utf8(input.take(end)).unwrap())
        };
        let mut input = Input::default();
        assert_eq!(line(&mut input), None);
        for piece in ["on", "e\nt", "wo\n\nx"] {
            input.bytes.extend_from_slice(piece.as_bytes());
        }
        assert_eq!(line(&mut input).unwrap(), "one\n");
        assert_eq!(input.take(1), b"t");
        assert_eq!(line(&mut input).unwrap(), "wo\n");
        assert_eq!(line(&mut input).unwrap(), "\n");
        assert_eq!(line(&mut input), None);
        input.bytes.extend_from_slice(b"yz\n");
        assert_eq!(line(&mut input).unwrap(), "xyz\n");
        assert!(input.left().is_empty());
    }

    #[test]
    fn old_peers_are_forgotten() {
        let mut peers = Peers::default();
        let at = |n: usize| SocketAddr::from(([10, 0, (n >> 8) as u8, n as u8], 1));
        (0..PEERS + 5).for_each(|n| peers.add(at(n)));
        peers.add(at(PEERS));
        assert_eq!((peers.known.len(), peers.order.len()), (PEERS, PEERS));
        assert!(!peers.known.contains_key(&Peers::key(&at(4))) && peers.known.contains_key(&Peers::key(&at(5))));
    }
}
