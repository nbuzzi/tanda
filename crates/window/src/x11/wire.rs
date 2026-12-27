//! The messages of X11: requests go out, and packets of 32 bytes come back, longer ones with the number of their words. All numbers are
//! little-endian, because the first byte of the connection says so.
use crate::input::Event;
use crate::Error;
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};

pub(crate) fn lost(text: impl std::fmt::Display) -> Error {
    Error::Lost(format!("the connection to the X server is lost: {text}"))
}

/// Numbers inside of a message. One that ends too early is an error.
pub(crate) trait Fields {
    fn part(&self, at: usize, len: usize) -> Result<&[u8], Error>;

    fn u8(&self, at: usize) -> Result<u8, Error> {
        self.part(at, 1).map(|b| b[0])
    }

    fn u16(&self, at: usize) -> Result<u16, Error> {
        self.part(at, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&self, at: usize) -> Result<u32, Error> {
        self.part(at, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

impl Fields for [u8] {
    fn part(&self, at: usize, len: usize) -> Result<&[u8], Error> {
        at.checked_add(len).and_then(|end| self.get(at..end)).ok_or_else(|| lost("it sent a message that is too short"))
    }
}

/// A request. Its length is written when it is sent.
pub(crate) struct Request(Vec<u8>);

impl Request {
    pub fn new(code: u8, detail: u8) -> Request {
        Request(vec![code, detail, 0, 0])
    }

    pub fn u16(mut self, value: u16) -> Request {
        self.0.extend(value.to_le_bytes());
        self
    }

    pub fn u32(mut self, value: u32) -> Request {
        self.0.extend(value.to_le_bytes());
        self
    }

    pub fn bytes(mut self, bytes: &[u8]) -> Request {
        self.0.extend(bytes);
        self
    }
}

/// A socket. What comes next, reading or writing, waits so long, or not at all.
pub(crate) trait Stream: Read + Write + Send {
    fn wait(&self, longest: Option<Duration>) -> std::io::Result<()>;
    /// All limits of time ask here. Tests have a clock of their own, which does not depend on how busy the computer is.
    fn now(&self) -> Instant {
        Instant::now()
    }
}

macro_rules! stream {
    ($name:ty) => {
        impl Stream for $name {
            fn wait(&self, longest: Option<Duration>) -> std::io::Result<()> {
                self.set_nonblocking(longest.is_none())?;
                if longest.is_some() {
                    self.set_read_timeout(longest)?;
                    self.set_write_timeout(longest)?;
                }
                Ok(())
            }
        }
    };
}
stream!(std::os::unix::net::UnixStream);
stream!(std::net::TcpStream);

/// The time that is left, or the error
pub(crate) fn left(now: Instant, end: Instant, error: &str) -> Result<Duration, Error> {
    end.checked_duration_since(now).filter(|left| !left.is_zero()).ok_or_else(|| lost(error))
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Screen {
    pub root: u32,
    pub black: u32,
    /// In pixels
    pub size: (u32, u32),
    pub depth: u8,
    pub big_endian: bool,
    pub keys: (u8, u8),
}

/// What waits to be looked at
pub(crate) enum Incoming {
    Event(Event),
    Packet(Vec<u8>),
    /// Here keys, buttons and movements were forgotten, because there were too many.
    Gap,
}

impl From<Event> for Incoming {
    fn from(event: Event) -> Incoming {
        Incoming::Event(event)
    }
}

/// The name of a way to log in, and its secret
pub(crate) type Login = (Vec<u8>, Vec<u8>);

pub(crate) struct Connection {
    stream: Box<dyn Stream>,
    /// What came and is not a whole packet yet
    inbox: Vec<u8>,
    pub events: VecDeque<Incoming>,
    /// The number of the last request
    sent: u16,
    /// The numbers for new things begin here, and where the free bits begin
    ids: (u32, u32),
    /// The most bytes of one request
    pub longest: usize,
    /// Until then everything has to be answered, while the window opens. After that each question has its own time.
    pub end: Option<Instant>,
    /// How long the server may take for an answer, or take in nothing. Tests have less of it.
    pub patience: Duration,
    /// The first byte of the events of the keyboard extension, when it is on
    pub keyboard: Option<u8>,
    /// Somebody destroyed the window. What the program still sent to it gives errors.
    gone: bool,
    pub screen: Screen,
}

/// The longest message that is read. A window gets nothing that comes near.
const LONGEST: usize = 16 << 20;
/// Packets that wait because the program asks for something else
const WAITING: usize = 100_000;
/// One look at what is there reads no more than the first number of bytes, and after the second one it also ends when the time is over.
/// Otherwise a server that sends without a pause would keep the program for ever.
const LOOK: (usize, usize) = (8 << 20, 64 << 10);
const LOOK_TIME: Duration = Duration::from_millis(20);

const SLOW: &str = "it does not answer";

/// Nobody waits longer than this at once.
const TURN: Duration = Duration::from_secs(1);

/// What a turn took beyond the time that it was given. The server is not to blame for it: this program was stopped, as with Ctrl+Z, or it
/// got no processor. So all limits move by that much.
fn beyond(stream: &dyn Stream, start: Instant, given: Duration) -> Duration {
    stream.now().saturating_duration_since(start).saturating_sub(given)
}

/// Reads exactly this much before the end.
fn read_all(stream: &mut dyn Stream, mut to: &mut [u8], end: &mut Instant) -> Result<(), Error> {
    while !to.is_empty() {
        let start = stream.now();
        let given = left(start, *end, SLOW)?.min(TURN);
        stream.wait(Some(given)).map_err(lost)?;
        let result = stream.read(to);
        *end += beyond(stream, start, given);
        match result {
            Ok(0) => return Err(lost("it ended")),
            Ok(count) => to = &mut to[count..],
            Err(e) if again(&e) => {}
            Err(e) => return Err(lost(e)),
        }
    }
    Ok(())
}

/// So much goes out at once. A local socket takes it piece by piece and begins to count its time anew with each, so of a big picture nobody
/// would see that the end has come. Linux makes two of 64 KB, and one of this.
pub(crate) const PIECE: usize = 1 << 15;

/// Writes all of it before the end. It gives up earlier when for as long as `patience` not a single byte is taken in.
fn write_all(stream: &mut dyn Stream, mut bytes: &[u8], end: &mut Instant, patience: Duration) -> Result<(), Error> {
    const FULL: &str = "it does not take in anything";
    let mut last = stream.now();
    while !bytes.is_empty() {
        let start = stream.now();
        let given = left(start, *end, FULL)?.min(patience).min(TURN);
        stream.wait(Some(given)).map_err(lost)?;
        let result = stream.write(&bytes[..bytes.len().min(PIECE)]);
        let more = beyond(stream, start, given);
        *end += more;
        last += more;
        match result {
            Ok(0) => return Err(lost("it ended")),
            Ok(count) => (bytes, last) = (&bytes[count..], stream.now()),
            Err(e) if again(&e) && stream.now().saturating_duration_since(last) >= patience => return Err(lost(FULL)),
            Err(e) if again(&e) => {}
            Err(e) => return Err(lost(e)),
        }
    }
    Ok(())
}

/// Nothing is wrong, it only was not ready.
fn again(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted)
}

impl Connection {
    /// Says hello, and reads what the server is. All that opens a window has to be done at the end.
    pub fn start(mut stream: Box<dyn Stream>, screen: usize, (name, secret): Login, mut end: Instant) -> Result<Connection, Error> {
        let padded = |bytes: &[u8]| [bytes, &[0; 3][..(4 - bytes.len() % 4) % 4]].concat();
        let mut hello = vec![b'l', 0];
        hello.extend([11, 0, name.len() as u16, secret.len() as u16, 0].iter().flat_map(|v: &u16| v.to_le_bytes()));
        hello.extend(padded(&name));
        hello.extend(padded(&secret));
        write_all(&mut *stream, &hello, &mut end, super::PATIENCE)?;
        let mut head = [0; 8];
        read_all(&mut *stream, &mut head, &mut end)?;
        let mut body = vec![0; usize::from(head.u16(6)?) * 4];
        read_all(&mut *stream, &mut body, &mut end)?;
        if head[0] != 1 {
            let reason = String::from_utf8_lossy(body.get(..usize::from(head[1])).unwrap_or(&body)).replace(char::is_control, " ");
            return Err(Error::NoScreen(format!("the X server does not let this program in: {}", reason.trim())));
        }
        let mut server = Connection {
            stream,
            inbox: vec![],
            events: VecDeque::new(),
            end: Some(end),
            patience: super::PATIENCE,
            keyboard: None,
            gone: false,
            sent: 0,
            ids: (body.u32(4)?, body.u32(8)?.trailing_zeros() % 32),
            longest: usize::from(body.u16(18)?) * 4,
            screen: Screen { big_endian: body.u8(22)? == 1, keys: (body.u8(26)?, body.u8(27)?), ..read_screen(&body, screen)? },
        };
        // The protocol promises 4096 words.
        if server.longest < 4096 * 4 {
            return Err(lost("it takes only messages that are too short"));
        }
        server.longest = server.longest.min(65_535 * 4);
        Ok(server)
    }

    /// A number for something new on the server
    pub fn id(&self, number: u32) -> u32 {
        self.ids.0 | number << self.ids.1
    }

    pub fn count(&mut self) {
        self.sent = self.sent.wrapping_add(1);
    }

    pub fn now(&self) -> Instant {
        self.stream.now()
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        // A big picture may take longer: a second for each 256 KB.
        let time = self.patience + Duration::from_secs((bytes.len() >> 18) as u64);
        let mut own = self.now() + time;
        write_all(&mut *self.stream, bytes, self.end.as_mut().unwrap_or(&mut own), self.patience)
    }

    pub fn send(&mut self, request: Request) -> Result<(), Error> {
        let mut bytes = request.0;
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        let words = (bytes.len() / 4) as u16;
        bytes[2..4].copy_from_slice(&words.to_le_bytes());
        self.count();
        self.write(&bytes)
    }

    /// Sends a request and waits for its answer. Events that come before it are kept.
    pub fn ask(&mut self, request: Request) -> Result<Vec<u8>, Error> {
        self.send(request)?;
        let mut own = self.now() + self.patience;
        loop {
            while let Some(packet) = self.packet()? {
                if packet[0] == 1 && packet.u16(2)? == self.sent {
                    return Ok(packet);
                }
                self.keep(packet)?;
            }
            let start = self.now();
            let given = left(start, self.end.unwrap_or(own), SLOW)?.min(TURN);
            self.stream.wait(Some(given)).map_err(lost)?;
            self.fill()?;
            *self.end.as_mut().unwrap_or(&mut own) += beyond(&*self.stream, start, given);
        }
    }

    /// Takes in what is there, without waiting. What does not fit into one look is there at the next one.
    pub fn read(&mut self) -> Result<(), Error> {
        self.stream.wait(None).map_err(lost)?;
        let (start, mut bytes) = (self.now(), 0);
        while bytes < LOOK.0 && (bytes < LOOK.1 || self.now().saturating_duration_since(start) < LOOK_TIME) {
            let count = self.fill()?;
            while let Some(packet) = self.packet()? {
                self.keep(packet)?;
            }
            if count == 0 {
                break;
            }
            bytes += count;
        }
        Ok(())
    }

    /// Keeps a packet that nobody waits for, when it says something about the window.
    pub(super) fn keep(&mut self, mut packet: Vec<u8>) -> Result<(), Error> {
        // Another keyboard (0) or another layout (1). Without the extension it is packet 34 that says so, and it is treated as that one.
        if self.keyboard == Some(packet[0] & 0x7F) && packet.u8(1)? < 2 {
            packet = vec![0; 32];
            (packet[0], packet[4]) = (34, 1);
        }
        let kind = packet[0] & 0x7F;
        match packet[0] {
            // The window or what is drawn into is not there any more.
            0 if self.gone && matches!(packet.u8(1)?, 3 | 9) => return Ok(()),
            0 => return Err(lost(format!("error {} for request {}", packet.u8(1)?, packet.u8(10)?))),
            17 if packet.u32(8)? == self.id(1) => self.gone = true,
            _ => {}
        }
        // Answers, and events that are not looked at. With 34 and 2 only the buttons of the mouse have other places.
        if !matches!(kind, 2..=6 | 9..=12 | 17 | 22 | 33 | 34) || kind == 34 && packet.u8(4)? == 2 {
            return Ok(());
        }
        // Of movements, sizes and the like only the last one counts.
        if let (6 | 12 | 22 | 34, Some(Incoming::Packet(last))) = (kind, self.events.back_mut()) {
            // A size names its window.
            if last[0] & 0x7F == kind && (kind != 22 || last[4..12] == packet[4..12]) {
                *last = packet;
                return Ok(());
            }
        }
        if self.events.len() >= WAITING {
            self.forget();
        }
        self.events.push_back(Incoming::Packet(packet));
        Ok(())
    }

    /// Makes room: what the user did is forgotten, and what the window is stays.
    fn forget(&mut self) {
        let kind = |event: &Incoming| match event {
            Incoming::Packet(packet) => packet[0] & 0x7F,
            _ => 0,
        };
        self.events.retain(|event| !matches!(kind(event), 2..=6 | 11) && !matches!(event, Incoming::Gap));
        if self.events.len() > WAITING / 2 {
            // Only the last one of each kind. No server does this.
            let mut seen = 0u128;
            let mut kept: VecDeque<_> = std::mem::take(&mut self.events);
            while let Some(event) = kept.pop_back() {
                let bit = 1 << kind(&event);
                if kind(&event) == 0 || seen & bit == 0 {
                    self.events.push_front(event);
                }
                seen |= bit;
            }
        }
        self.events.push_front(Incoming::Gap);
    }

    /// Reads once, and gives how many bytes came: 0 when nothing is there yet.
    fn fill(&mut self) -> Result<usize, Error> {
        let mut some = [0; 4096];
        match self.stream.read(&mut some) {
            Ok(0) => Err(lost("it ended")),
            Ok(count) => {
                self.inbox.extend(&some[..count]);
                Ok(count)
            }
            Err(e) if again(&e) => Ok(0),
            Err(e) => Err(lost(e)),
        }
    }

    /// The next packet, when all of it is there
    fn packet(&mut self) -> Result<Option<Vec<u8>>, Error> {
        if self.inbox.len() < 32 {
            return Ok(None);
        }
        let more = if matches!(self.inbox[0], 1 | 35) { self.inbox.u32(4)? as usize } else { 0 };
        let len = more.saturating_mul(4).saturating_add(32);
        if len > LONGEST {
            return Err(lost("it sent a message that is too long"));
        }
        Ok((self.inbox.len() >= len).then(|| self.inbox.drain(..len).collect()))
    }
}

/// Finds the screen, and a way to show 0x00RRGGBB on it
fn read_screen(body: &[u8], wanted: usize) -> Result<Screen, Error> {
    let vendor = usize::from(body.u16(16)?).next_multiple_of(4);
    let (screens, formats) = (body.u8(20)?, usize::from(body.u8(21)?));
    // For each depth how many bits a pixel takes
    let bits = |depth: u8| (0..formats).map(|i| 32 + vendor + i * 8).find(|at| body.u8(*at) == Ok(depth)).map(|at| body.u8(at + 1));
    let mut at = 32 + vendor + formats * 8;
    for number in 0..usize::from(screens) {
        let (root, black, visual) = (body.u32(at)?, body.u32(at + 12)?, body.u32(at + 32)?);
        let size = (body.u16(at + 20)?.into(), body.u16(at + 22)?.into());
        let (depth, depths) = (body.u8(at + 38)?, body.u8(at + 39)?);
        at += 40;
        let mut good = false;
        for _ in 0..depths {
            let visuals = usize::from(body.u16(at + 2)?);
            at += 8;
            for _ in 0..visuals {
                let masks = [body.u32(at + 8)?, body.u32(at + 12)?, body.u32(at + 16)?];
                good |= body.u32(at)? == visual && body.u8(at + 4)? == 4 && masks == [0xFF_0000, 0xFF00, 0xFF];
                at += 24;
            }
        }
        if number == wanted {
            if !good || bits(depth) != Some(Ok(32)) {
                return Err(Error::NoScreen(format!("the X server has a screen with {depth} bits for a pixel, and 24 are needed")));
            }
            return Ok(Screen { root, black, size, depth, ..Screen::default() });
        }
    }
    Err(Error::NoScreen(format!("the X server has no screen {wanted}")))
}
