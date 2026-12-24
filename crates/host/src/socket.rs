//! TCP and UDP for programs, with nothing underneath but the system.
//!
//! No call to the system waits: every socket gives up at once when there is nothing to do, and `LocalHost::until` waits in short pieces,
//! between which it looks at the clock, at whether the run was stopped and at whether the socket was closed. No lock is held while
//! waiting, except the one that keeps two threads from mixing what they write.
use crate::grants::{not_allowed, refused, undeclared};
use crate::{lock, net, wrong, LocalHost};
use std::collections::{HashMap, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};
use tanda_core::net::Local;
use tanda_core::open::{Kind, Thing};
use tanda_core::{Effect, Error, Value};
use url::Host;

/// A longer wait is made of pieces of this length, so everything that ends one is noticed after this time at the latest.
const PIECE: Duration = Duration::from_millis(50);
/// To find a name and reach it
const REACH: Duration = Duration::from_secs(30);
/// Most that one `read` gives
const CHUNK: usize = 64 << 10;
/// Most that is given to the system at once. Windows takes any size when there is any room, and keeps it all in memory.
const SEND: usize = 64 << 10;
/// The longest line of `read_line`. The other side decides how much it sends, so this is no limit of the program (R009).
const LINE: usize = 1 << 20;
/// The most that fits into one packet of UDP over IPv4
const PACKET: usize = 65_507;
/// So many addresses are remembered for `receive` and `reply`.
const PEERS: usize = 10_000;

fn network(msg: String) -> Error {
    Error::new("R013", msg)
}

// ---- what is kept ----

pub struct Tcp {
    stream: TcpStream,
    closed: AtomicBool,
    /// What came and was not asked for yet
    input: Mutex<Input>,
    /// Whoever has it is the one that writes.
    output: Mutex<()>,
}

impl Tcp {
    fn new(stream: TcpStream) -> io::Result<Tcp> {
        stream.set_nonblocking(true)?;
        // A program writes whole messages, and waiting for more only makes them late. Not every system can: then it is slower.
        let _ = stream.set_nodelay(true);
        Ok(Tcp { stream, closed: AtomicBool::new(false), input: Mutex::default(), output: Mutex::default() })
    }
}

impl Thing for Tcp {
    fn close(&self) {
        self.closed.store(true, SeqCst);
        // Wakes who waits. An error means that there is no connection any more.
        let _ = self.stream.shutdown(Shutdown::Both);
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
}

/// Is there nothing yet? Everything else is an answer, also an error.
fn nothing(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

impl Input {
    /// More from the other side, after what is there already
    fn more(&mut self, mut stream: &TcpStream, buffer: &mut [u8]) -> io::Result<usize> {
        match self.error.take() {
            Some(e) => Err(e),
            None => stream.read(buffer),
        }
    }
    fn left(&self) -> &[u8] {
        &self.bytes[self.start..]
    }
    fn take(&mut self, n: usize) -> Vec<u8> {
        let out = self.left()[..n].to_vec();
        self.start += n;
        self.seen = self.start;
        // Moving the rest is only worth it when it is the smaller part.
        if self.start * 2 >= self.bytes.len() {
            self.bytes.drain(..self.start);
            (self.start, self.seen) = (0, 0);
        }
        out
    }
    /// A line with its end
    fn line(&mut self) -> Option<Vec<u8>> {
        let end = self.bytes[self.seen..].iter().position(|b| *b == b'\n');
        match end {
            Some(i) => Some(self.take(self.seen + i + 1 - self.start)),
            None => {
                self.seen = self.bytes.len();
                None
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

/// Who may answer and be answered. The oldest ones are forgotten.
#[derive(Default)]
struct Peers {
    known: HashMap<(IpAddr, u16), SocketAddr>,
    order: VecDeque<(IpAddr, u16)>,
}

impl Peers {
    fn key(address: &SocketAddr) -> (IpAddr, u16) {
        (address.ip().to_canonical(), address.port())
    }
    fn add(&mut self, address: SocketAddr) {
        let key = Peers::key(&address);
        if self.known.insert(key, address).is_none() {
            self.order.push_back(key);
            if self.order.len() > PEERS {
                self.order.pop_front().map(|old| self.known.remove(&old));
            }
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

fn show(address: SocketAddr) -> String {
    SocketAddr::new(address.ip().to_canonical(), address.port()).to_string()
}

// ---- waiting ----

#[derive(Clone, Copy, PartialEq)]
enum For {
    Input,
    Output,
}

/// Waits until there is something to do, or this long. Too early is no harm: the caller tries again.
#[cfg(unix)]
fn pause(socket: &impl std::os::fd::AsRawFd, what: For, time: Duration) {
    let events = if what == For::Input { libc::POLLIN } else { libc::POLLOUT };
    let mut look = libc::pollfd { fd: socket.as_raw_fd(), events, revents: 0 };
    let millis = time.as_micros().div_ceil(1000) as libc::c_int;
    // SAFETY: the socket is borrowed and so open, and only this one struct is written. An error only makes the pause shorter.
    if unsafe { libc::poll(&mut look, 1, millis) } < 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[cfg(windows)]
fn pause(socket: &impl std::os::windows::io::AsRawSocket, what: For, time: Duration) {
    use windows_sys::Win32::Networking::WinSock::{WSAPoll, POLLRDNORM, POLLWRNORM, WSAPOLLFD};
    let events = if what == For::Input { POLLRDNORM } else { POLLWRNORM };
    let mut look = WSAPOLLFD { fd: socket.as_raw_socket() as _, events, revents: 0 };
    let millis = time.as_micros().div_ceil(1000) as i32;
    // SAFETY: the socket is borrowed and so open, and only this one struct is written. An error only makes the pause shorter.
    if unsafe { WSAPoll(&mut look, 1, millis) } < 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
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
    /// How long the next piece of a wait may be, or the error that ends it: the time is over, the run was stopped, or another thread of
    /// `par_map` failed before. Everything that waits asks here.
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

    /// What may take long and cannot be interrupted, in a thread that is left alone when the run ends before it. It ends by itself.
    fn aside<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> Result<T, Error> {
        let (send, wait) = mpsc::channel();
        let thread = std::thread::Builder::new().spawn(move || send.send(work()));
        thread.map_err(|e| network(format!("cannot start a thread to reach the network: {e}")))?;
        loop {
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
        let stream = self.aside(move || target.dial())?.map_err(|why| network(format!("cannot connect to {shown}: {why}")))?;
        self.keep_tcp(stream)
    }

    fn keep_tcp(&self, stream: TcpStream) -> Result<Value, Error> {
        self.keep("Tcp", Tcp::new(stream).map_err(|e| network(format!("the connection cannot be used: {e}")))?)
    }

    pub fn listen(&self, text: &str) -> Result<Value, Error> {
        let place = self.spot(text)?;
        let socket = TcpListener::bind((place.ip, place.port)).and_then(|s| s.set_nonblocking(true).map(|()| s));
        let socket = socket.map_err(|e| cannot_listen(place, e))?;
        self.keep("Listener", Listener { socket, closed: AtomicBool::new(false), next: Mutex::default() })
    }

    pub fn tcp(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        let tcp = self.thing::<Tcp>(args)?;
        let wait = Wait { kind: "Tcp", socket: &tcp.stream, closed: &tcp.closed, what: For::Input };
        match name {
            "tcp.read" => {
                let Some(Value::Int(max)) = args.get(1) else { return Err(wrong()) };
                let max = usize::try_from(*max).ok().filter(|n| *n > 0);
                let max =
                    max.ok_or_else(|| Error::new("R001", "read takes how many bytes to read at most, and that is 1 or more"))?.min(CHUNK);
                let mut buffer = vec![];
                let read = self.always(&wait, || {
                    let mut input = lock(&tcp.input);
                    let there = input.left().len().min(max);
                    if there > 0 {
                        return Ok(input.take(there));
                    }
                    buffer.resize(max, 0);
                    let n = input.more(&tcp.stream, &mut buffer)?;
                    buffer.truncate(n);
                    Ok(std::mem::take(&mut buffer))
                })?;
                Ok(Value::Bytes(Arc::new(read.map_err(broken)?)))
            }
            "tcp.read_line" => {
                let line = self.always(&wait, || {
                    let mut input = lock(&tcp.input);
                    loop {
                        if let Some(line) = input.line() {
                            return Ok(Ok(line));
                        }
                        if input.left().len() > LINE {
                            return Ok(Err(network(format!("the other side sent more than {} MB without the end of a line", LINE >> 20))));
                        }
                        let mut buffer = [0; 8 << 10];
                        match input.more(&tcp.stream, &mut buffer)? {
                            0 => {
                                let rest = input.left().len();
                                return Ok(Ok(input.take(rest)));
                            }
                            n => input.bytes.extend_from_slice(&buffer[..n]),
                        }
                    }
                })?;
                let mut line = line.map_err(broken)??;
                if line.is_empty() {
                    return Ok(Value::None);
                }
                if line.last() == Some(&b'\n') {
                    line.pop();
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                }
                let line = String::from_utf8(line).map_err(|_| Error::new("R004", "the line is not text in UTF-8: read gives bytes"))?;
                Ok(Value::some(Value::str(line)))
            }
            "tcp.wait" => {
                let mut one = [0];
                self.ready(&wait, args, || {
                    let mut input = lock(&tcp.input);
                    if input.left().is_empty() && input.error.is_none() {
                        match tcp.stream.peek(&mut one) {
                            Err(e) if nothing(&e) => return Err(e),
                            other => input.error = other.err(),
                        }
                    }
                    Ok(())
                })
            }
            _ => {
                let mut data = bytes(args, 1)?;
                let wait = Wait { what: For::Output, ..wait };
                let _mine = loop {
                    wait.check()?;
                    match tcp.output.try_lock() {
                        Ok(mine) => break mine,
                        Err(TryLockError::Poisoned(e)) => break e.into_inner(),
                        Err(TryLockError::WouldBlock) => std::thread::sleep(self.piece()?.min(Duration::from_millis(2))),
                    }
                };
                wait.check()?;
                while !data.is_empty() {
                    self.piece()?;
                    match self.always(&wait, || (&tcp.stream).write(&data[..data.len().min(SEND)]))? {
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
        let accept = || match listener.socket.accept() {
            // Who came is gone already.
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset) => Err(ErrorKind::Interrupted.into()),
            other => other.map(|(stream, _)| stream),
        };
        match name {
            "listener.accept" => {
                let stream = self.always(&wait, || match lock(&listener.next).take() {
                    Some(next) => next,
                    None => accept(),
                })?;
                self.keep_tcp(stream.map_err(|e| network(format!("cannot accept a connection: {e}")))?)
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
        let socket = UdpSocket::bind((place.ip, place.port)).and_then(|s| s.set_nonblocking(true).map(|()| s));
        self.keep("Udp", Udp::new(Some(socket.map_err(|e| cannot_listen(place, e))?)))
    }

    pub fn packets(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        let udp = self.thing::<Udp>(args)?;
        if name == "udp.send_to" {
            let data = bytes(args, 2)?;
            let target = self.target(crate::text(args, 1)?, "send to")?;
            let shown = target.to_string();
            let all = self.aside(move || target.addresses())?.map_err(|why| network(format!("cannot send to {shown}: {why}")))?;
            if udp.socket.get().is_none() {
                let socket = UdpSocket::bind((own_address(&all), 0)).and_then(|s| s.set_nonblocking(true).map(|()| s));
                // Another thread may have been first, and its socket is used then.
                let _ = udp.socket.set(socket.map_err(|e| network(format!("cannot use UDP: {e}")))?);
            }
            let own = udp.socket()?.local_addr().map_err(|e| network(format!("cannot use UDP: {e}")))?.ip();
            let to = pick(own, &all).map_err(|why| network(format!("cannot send to {shown}: this Udp {why}")))?;
            lock(&udp.peers).add(to);
            return self.send(&udp, to, data);
        }
        if name == "udp.reply" {
            let (to, data) = (crate::text(args, 1)?, bytes(args, 2)?);
            let known = to.parse().ok().and_then(|a| lock(&udp.peers).known.get(&Peers::key(&a)).copied());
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
            let (n, from) = match socket.recv_from(&mut inbox.buffer) {
                // Windows says here that nobody took a packet that was sent before.
                Err(e) if e.kind() == ErrorKind::ConnectionReset => return Err(ErrorKind::Interrupted.into()),
                other => other?,
            };
            let mut peers = lock(&udp.peers);
            if udp.listens {
                peers.add(from);
            } else if !peers.known.contains_key(&Peers::key(&from)) {
                return Err(ErrorKind::Interrupted.into());
            }
            Ok((from, inbox.buffer[..n].to_vec()))
        };
        match name {
            "udp.receive" => {
                let packet = self.always(&wait, || take(&mut lock(&udp.inbox)))?;
                let (from, data) = packet.map_err(|e| network(format!("cannot receive: {e}")))?;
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
        sent.map(|_| Value::Unit).map_err(|e| network(format!("cannot send to {}: {e}", show(to))))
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

fn port(address: io::Result<SocketAddr>) -> Result<Value, Error> {
    address.map(|a| Value::Int(a.port().into())).map_err(|e| network(format!("the port cannot be found out: {e}")))
}

fn bytes(args: &[Value], at: usize) -> Result<&[u8], Error> {
    match args.get(at) {
        Some(Value::Str(text)) => Ok(text.as_bytes()),
        Some(Value::Bytes(bytes)) => Ok(bytes),
        _ => Err(wrong()),
    }
}

fn broken(e: io::Error) -> Error {
    network(match e.kind() {
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe | ErrorKind::WriteZero => {
            "the other side has closed the connection".into()
        }
        _ => format!("the connection broke: {e}"),
    })
}

fn cannot_listen(place: Local, e: io::Error) -> Error {
    let why = match e.kind() {
        ErrorKind::AddrInUse => "another program has this port, or this one has it already".into(),
        ErrorKind::AddrNotAvailable => "this computer does not have this address".into(),
        ErrorKind::PermissionDenied => "the system does not let you use this port".into(),
        _ => e.to_string(),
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
        let bad = |why: &str| network(format!("{text:?} {why}: write a host and a port, as in \"example.com:80\""));
        if text.contains("://") {
            return Err(bad("is the address of a page"));
        }
        let (name, port) =
            text.rsplit_once(':').filter(|(name, _)| !name.starts_with('[') || name.ends_with(']')).ok_or_else(|| bad("has no port"))?;
        if name.contains(':') && !name.starts_with('[') {
            return Err(bad("needs brackets around its IPv6 address"));
        }
        let port = port.parse().ok().filter(|p: &u16| *p > 0 && port.bytes().all(|b| b.is_ascii_digit()));
        let port = port.ok_or_else(|| bad("has no port from 1 to 65535"))?;
        let host = net::host(name).ok_or_else(|| bad("is not an address"))?;
        Ok(Target { host, port })
    }

    fn addresses(&self) -> Result<Vec<SocketAddr>, String> {
        let all: Vec<SocketAddr> = match &self.host {
            Host::Ipv4(ip) => vec![(*ip, self.port).into()],
            Host::Ipv6(ip) => vec![(*ip, self.port).into()],
            Host::Domain(name) => (name.as_str(), self.port)
                .to_socket_addrs()
                .map_err(|_| "there is no computer with this name, or it cannot be found")?
                .collect(),
        };
        if all.is_empty() {
            return Err("this name has no address".into());
        }
        Ok(all)
    }

    /// Tries the addresses of the name one after the other.
    fn dial(&self) -> Result<TcpStream, String> {
        let end = Instant::now() + REACH;
        let mut why = String::new();
        for address in self.addresses()? {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match TcpStream::connect_timeout(&address, left) {
                Ok(stream) => return Ok(stream),
                Err(e) if e.kind() == ErrorKind::ConnectionRefused => why = "the connection was refused, nothing answers there".into(),
                Err(e) if e.kind() == ErrorKind::TimedOut => {}
                Err(e) => why = e.to_string(),
            }
        }
        Err(if why.is_empty() { format!("nobody answered within {} seconds", REACH.as_secs()) } else { why })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tanda_core::Host as _;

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
        let mut input = Input::default();
        assert_eq!(input.line(), None);
        for piece in ["on", "e\nt", "wo\n\nx"] {
            input.bytes.extend_from_slice(piece.as_bytes());
        }
        let line = |input: &mut Input| input.line().map(|l| String::from_utf8(l).unwrap());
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
