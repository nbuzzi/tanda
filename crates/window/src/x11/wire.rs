//! The messages of X11: requests go out, and packets of 32 bytes come back, longer ones with the number of their words. All numbers are
//! little-endian, because the first byte of the connection says so.
use crate::input::Event;
use crate::Error;
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::time::Instant;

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

/// A socket. Reading can be told not to wait.
pub(crate) trait Stream: Read + Write + Send {
    fn wait(&self, wait: bool) -> std::io::Result<()>;
}

impl Stream for std::os::unix::net::UnixStream {
    fn wait(&self, wait: bool) -> std::io::Result<()> {
        self.set_nonblocking(!wait)
    }
}

impl Stream for std::net::TcpStream {
    fn wait(&self, wait: bool) -> std::io::Result<()> {
        self.set_nonblocking(!wait)
    }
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
    pub screen: Screen,
}

/// The longest message that is read. A window gets nothing that comes near.
const LONGEST: usize = 16 << 20;
/// Packets that wait because the program asks for something else
const WAITING: usize = 100_000;

impl Connection {
    /// Says hello, and reads what the server is
    pub fn start(mut stream: Box<dyn Stream>, screen: usize, (name, secret): Login) -> Result<Connection, Error> {
        let padded = |bytes: &[u8]| [bytes, &[0; 3][..(4 - bytes.len() % 4) % 4]].concat();
        let mut hello = vec![b'l', 0];
        hello.extend([11, 0, name.len() as u16, secret.len() as u16, 0].iter().flat_map(|v: &u16| v.to_le_bytes()));
        hello.extend(padded(&name));
        hello.extend(padded(&secret));
        stream.write_all(&hello).map_err(lost)?;
        let mut head = [0; 8];
        stream.read_exact(&mut head).map_err(lost)?;
        let mut body = vec![0; usize::from(head.u16(6)?) * 4];
        stream.read_exact(&mut body).map_err(lost)?;
        if head[0] != 1 {
            let reason = String::from_utf8_lossy(body.get(..usize::from(head[1])).unwrap_or(&body)).replace(['\n', '\0'], " ");
            return Err(Error::NoScreen(format!("the X server does not let this program in: {}", reason.trim())));
        }
        let mut server = Connection {
            stream,
            inbox: vec![],
            events: VecDeque::new(),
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

    pub fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.stream.write_all(bytes).map_err(|e| match e.kind() {
            ErrorKind::WouldBlock | ErrorKind::TimedOut => lost("it does not take in anything"),
            _ => lost(e),
        })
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
        let start = Instant::now();
        loop {
            while let Some(packet) = self.packet()? {
                if packet[0] == 1 && packet.u16(2)? == self.sent {
                    return Ok(packet);
                }
                self.keep(packet)?;
            }
            if start.elapsed() > super::PATIENCE {
                return Err(lost("it does not answer"));
            }
            self.fill()?;
        }
    }

    /// Takes in what is there, without waiting
    pub fn read(&mut self) -> Result<(), Error> {
        self.stream.wait(false).map_err(lost)?;
        let mut result = Ok(true);
        while let Ok(true) = result {
            result = self.fill();
            while let Some(packet) = self.packet()? {
                self.keep(packet)?;
            }
        }
        self.stream.wait(true).map_err(lost)?;
        result.map(|_| ())
    }

    fn keep(&mut self, packet: Vec<u8>) -> Result<(), Error> {
        match packet[0] {
            0 => Err(lost(format!("error {} for request {}", packet.u8(1)?, packet.u8(10)?))),
            // An answer that nobody waits for, or an event of an extension
            1 | 35 => Ok(()),
            _ if self.events.len() >= WAITING => Err(lost("it sends too much")),
            _ => {
                self.events.push_back(Incoming::Packet(packet));
                Ok(())
            }
        }
    }

    /// Reads once. It is false when nothing is there yet.
    fn fill(&mut self) -> Result<bool, Error> {
        let mut some = [0; 4096];
        match self.stream.read(&mut some) {
            Ok(0) => Err(lost("it ended")),
            Ok(count) => {
                self.inbox.extend(&some[..count]);
                Ok(true)
            }
            Err(e) => match e.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut => Ok(false),
                ErrorKind::Interrupted => Ok(true),
                _ => Err(lost(e)),
            },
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
