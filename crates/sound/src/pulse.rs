//! The server for sound of a Linux desktop, spoken to directly over its socket: no library is needed, and none is loaded. PulseAudio and
//! PipeWire understand the same messages. The server mixes the programs, changes the format, and moves the sound to another device when
//! one goes away. `wire.rs` writes and reads the messages.
//!
//! The numbers are those of version 14 of the "native protocol" of PulseAudio. It has everything that is needed here, and every server of
//! the last 15 years knows it.
use crate::mixer::Frame;
use crate::output::{Device, READY};
use crate::{Error, RATE};
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use wire::{Fields, Message, Stream};

pub(crate) mod wire;

const VERSION: u32 = 14;
/// Longer than this no server needs for an answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// So long one look for messages waits.
const GLANCE: Duration = Duration::from_millis(100);
const FRAME: usize = size_of::<Frame>();
/// The biggest message that is read. A real one has less than 1 KB.
const LONGEST: usize = 1 << 16;
/// "None" as a number, and "as you like" for sizes
const NONE: u32 = u32::MAX;

const ERROR: u32 = 0;
const REPLY: u32 = 2;
const CREATE_STREAM: u32 = 3;
const AUTH: u32 = 8;
const SET_NAME: u32 = 9;
const DRAIN: u32 = 12;
const REQUEST: u32 = 61;
const UNDERFLOW: u32 = 63;
const KILLED: u32 = 64;

const FLOAT_LITTLE: u8 = 5;
const NO_SUCH_THING: u32 = 5;

fn lost(text: impl std::fmt::Display) -> Error {
    Error::Lost(format!("the connection to the server for sound is lost: {text}"))
}

pub(crate) struct Client {
    stream: Box<dyn Stream>,
    /// What came in and was not looked at yet
    input: Vec<u8>,
    output: Vec<u8>,
    tag: u32,
    channel: u32,
    /// Bytes that the server wants
    wanted: usize,
    gaps: u64,
}

pub(crate) fn open() -> Result<Box<dyn Device>, Error> {
    Ok(Box::new(Client::start(connect()?, &cookie())?))
}

impl Client {
    pub(crate) fn start(stream: Box<dyn Stream>, cookie: &[u8; 256]) -> Result<Client, Error> {
        stream.patience(GLANCE, PATIENCE).map_err(lost)?;
        let mut client = Client { stream, input: vec![], output: vec![], tag: 0, channel: NONE, wanted: 0, gaps: 0 };
        let theirs = client.ask(AUTH, Message::default().u32(VERSION).bytes(cookie))?.as_slice().u32()? & 0xFFFF;
        if theirs < VERSION {
            return Err(Error::NoDevice(format!("the server for sound is too old: it speaks version {theirs}, and {VERSION} is needed")));
        }
        client.ask(SET_NAME, Message::default().properties(&[("application.name", "Tanda")]))?;

        let ready = (READY.as_millis() as usize * RATE as usize / 1000 * FRAME) as u32;
        let volume = 0x1_0000;
        let create = Message::default()
            .format(FLOAT_LITTLE, 2, RATE)
            // Front left, front right
            .channels(&[1, 2])
            .u32(NONE)
            .no_text()
            // The longest buffer, not paused, how much shall lie ready, how much before it begins, and the least that is asked for
            .u32(NONE)
            .flag(false)
            .u32(ready)
            .u32(NONE)
            .u32(ready / 4)
            .u32(0)
            .volumes(&[volume, volume])
            // The server may change channels, format and rate, and move the stream.
            .flags(&[false; 7])
            // Not muted, and the delay counts for all of the way to the device
            .flags(&[false, true])
            .properties(&[("media.name", "Tanda"), ("media.role", "game")])
            // The volume is the one that the user gave Tanda before. It asks for more only when it is time.
            .flags(&[false, false]);
        let answer = client.ask(CREATE_STREAM, create)?;
        let mut answer = answer.as_slice();
        client.channel = answer.u32()?;
        answer.u32()?;
        client.want(answer.u32()?);
        Ok(client)
    }

    fn want(&mut self, bytes: u32) {
        // Never more than a second, whatever it says
        self.wanted = self.wanted.saturating_add(bytes as usize).min(RATE as usize * FRAME);
    }

    fn send(&mut self, command: u32, message: Message) -> Result<u32, Error> {
        self.tag = self.tag.wrapping_add(1);
        let head = Message::default().u32(command).u32(self.tag);
        self.output.clear();
        wire::head(&mut self.output, head.0.len() + message.0.len(), NONE);
        self.output.extend(head.0);
        self.output.extend(message.0);
        self.stream.write_all(&self.output).map_err(lost)?;
        Ok(self.tag)
    }

    fn ask(&mut self, command: u32, message: Message) -> Result<Vec<u8>, Error> {
        self.ask_within(command, message, PATIENCE)
    }

    fn ask_within(&mut self, command: u32, message: Message, patience: Duration) -> Result<Vec<u8>, Error> {
        let (tag, start) = (self.send(command, message)?, Instant::now());
        while start.elapsed() < patience {
            let Some(packet) = self.receive()? else { continue };
            let mut fields = packet.as_slice();
            match (fields.u32()?, fields.u32()?) {
                (REPLY, t) if t == tag => return Ok(fields.to_vec()),
                (ERROR, t) if t == tag => {
                    let code = fields.u32()?;
                    return Err(Error::NoDevice(match (command, code) {
                        (CREATE_STREAM, NO_SUCH_THING) => "this computer has no device for sound".into(),
                        (AUTH, _) => format!("the server for sound does not let this program in: error {code}"),
                        _ => format!("the server for sound refuses to play: error {code}"),
                    }));
                }
                (kind, _) => self.event(kind, &packet)?,
            }
        }
        Err(lost("it does not answer"))
    }

    /// The next message that is no sound. None when there is none for a moment
    fn receive(&mut self) -> Result<Option<Vec<u8>>, Error> {
        loop {
            while let Some((head, rest)) = self.input.split_first_chunk::<{ wire::HEAD }>() {
                let (size, channel) = wire::read_head(head);
                if size > LONGEST {
                    return Err(lost("it sent a message that is too long"));
                }
                let Some(body) = rest.get(..size) else { break };
                let packet = (channel == NONE).then(|| body.to_vec());
                self.input.drain(..wire::HEAD + size);
                if packet.is_some() {
                    return Ok(packet);
                }
            }
            let mut some = [0; 4096];
            match self.stream.read(&mut some) {
                Ok(0) => return Err(lost("it was closed")),
                Ok(n) => self.input.extend(&some[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => return Ok(None),
                Err(e) => return Err(lost(e)),
            }
        }
    }

    fn event(&mut self, kind: u32, packet: &[u8]) -> Result<(), Error> {
        let mut fields = packet;
        let (_, _) = (fields.u32()?, fields.u32()?);
        match kind {
            REQUEST if fields.u32()? == self.channel => self.want(fields.u32()?),
            UNDERFLOW if fields.u32()? == self.channel => self.gaps += 1,
            KILLED if fields.u32()? == self.channel => return Err(lost("it ended the sound")),
            _ => {}
        }
        Ok(())
    }
}

impl Device for Client {
    fn room(&mut self) -> Result<usize, Error> {
        // Not without an end, whatever the server talks about
        for _ in 0..100 {
            if self.wanted >= FRAME {
                break;
            }
            let Some(packet) = self.receive()? else { return Ok(0) };
            self.event(packet.as_slice().u32()?, &packet)?;
        }
        Ok(self.wanted / FRAME)
    }

    fn write(&mut self, samples: &[Frame]) -> Result<(), Error> {
        self.output.clear();
        wire::head(&mut self.output, samples.len() * FRAME, self.channel);
        self.output.extend(samples.iter().flatten().flat_map(|s| s.to_le_bytes()));
        self.wanted = self.wanted.saturating_sub(samples.len() * FRAME);
        self.stream.write_all(&self.output).map_err(lost)
    }

    fn gaps(&mut self) -> u64 {
        std::mem::take(&mut self.gaps)
    }

    fn finish(&mut self) {
        let _ = self.ask_within(DRAIN, Message::default().u32(self.channel), 2 * GLANCE);
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Address {
    Local(PathBuf),
    Far(String, u16),
}

/// PULSE_SERVER names one or more servers, such as `unix:/run/pulse/native` or `tcp:host:4713`. A name in braces before it is the
/// computer that it is for.
pub(crate) fn parse(servers: &str) -> Vec<Address> {
    let one = |text: &str| {
        let text = text.strip_prefix('{').and_then(|t| t.split_once('}')).map_or(text, |(_, rest)| rest);
        if let Some(path) = text.strip_prefix("unix:").or(text.starts_with('/').then_some(text)) {
            return Some(Address::Local(path.into()));
        }
        let text = ["tcp:", "tcp4:", "tcp6:"].iter().find_map(|kind| text.strip_prefix(kind)).unwrap_or(text);
        let (host, port) = match text.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') || host.ends_with(']') => (host, port.parse().ok()?),
            _ => (text, 4713),
        };
        let host = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
        (!host.is_empty()).then(|| Address::Far(host.into(), port))
    };
    servers.split_whitespace().filter_map(one).collect()
}

fn addresses() -> Vec<Address> {
    if let Some(servers) = std::env::var("PULSE_SERVER").ok().filter(|s| !s.trim().is_empty()) {
        return parse(&servers);
    }
    let folder = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let run = folder("XDG_RUNTIME_DIR").or_else(|| Some(format!("/run/user/{}", std::fs::metadata("/proc/self").ok()?.uid()).into()));
    let folders = [folder("PULSE_RUNTIME_PATH"), run.map(|r| r.join("pulse"))];
    folders.into_iter().flatten().map(|f| Address::Local(f.join("native"))).collect()
}

fn connect() -> Result<Box<dyn Stream>, Error> {
    let mut why = String::new();
    for address in addresses() {
        let (name, tried) = match &address {
            Address::Local(path) => (path.display().to_string(), UnixStream::connect(path).map(|s| Box::new(s) as Box<dyn Stream>)),
            Address::Far(host, port) => (format!("{host}:{port}"), far(host, *port)),
        };
        match tried {
            Ok(stream) => return Ok(stream),
            Err(error) => why = format!(": {name}: {error}"),
        }
    }
    Err(Error::NoDevice(format!("there is no sound on this computer: neither PipeWire nor PulseAudio answers{why}")))
}

fn far(host: &str, port: u16) -> std::io::Result<Box<dyn Stream>> {
    let mut last = std::io::Error::from(ErrorKind::NotFound);
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, PATIENCE) {
            Ok(stream) => return stream.set_nodelay(true).map(|()| Box::new(stream) as Box<dyn Stream>),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// What shows PulseAudio that the program belongs to the user. Without it, it looks at who opened the socket. PipeWire never asks.
fn cookie() -> [u8; 256] {
    let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = env("HOME");
    let config = env("XDG_CONFIG_HOME").or_else(|| Some(home.as_ref()?.join(".config")));
    let files = [env("PULSE_COOKIE"), config.map(|c| c.join("pulse/cookie")), home.map(|h| h.join(".pulse-cookie"))];
    files.into_iter().flatten().find_map(|f| std::fs::read(f).ok()?.try_into().ok()).unwrap_or([0; 256])
}

#[cfg(test)]
impl Client {
    /// As if it had written everything that the server wanted
    pub(crate) fn wanted_nothing(&mut self) {
        self.wanted = 0;
    }
}
