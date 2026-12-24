//! Where the X server is, from DISPLAY, and the key to it, from the file of XAUTHORITY.
use super::wire::{left, Login, Stream};
use crate::Error;
use std::io::{ErrorKind, Read};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// `host:number.screen`. Without a host it is this computer.
#[derive(Debug, PartialEq)]
pub(crate) struct Display {
    pub host: Option<String>,
    pub number: u16,
    pub screen: usize,
}

pub(crate) fn parse(display: &str) -> Option<Display> {
    let (host, rest) = display.rsplit_once(':')?;
    let (number, screen) = rest.split_once('.').unwrap_or((rest, "0"));
    let host = host.rsplit_once('/').map_or(host, |(_, host)| host);
    let host = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    let host = (!host.is_empty() && host != "unix").then(|| host.to_string());
    Some(Display { host, number: number.parse().ok()?, screen: screen.parse().ok()? })
}

pub(super) fn connect(end: Instant) -> Result<(Box<dyn Stream>, usize, Login), Error> {
    let display = std::env::var("DISPLAY").unwrap_or_default();
    if display.is_empty() {
        let why = match std::env::var_os("WAYLAND_DISPLAY") {
            Some(_) => "there is only Wayland, and Tanda needs Xwayland for a window: DISPLAY is not set",
            None => "there is no screen for a window: DISPLAY is not set",
        };
        return Err(Error::NoScreen(why.into()));
    }
    let found = parse(&display).ok_or_else(|| Error::NoScreen(format!("DISPLAY is {display:?}, which names no X server")))?;
    let fail = |e: std::io::Error| Error::NoScreen(format!("there is no X server at {display}: {e}"));
    let (stream, peer): (Box<dyn Stream>, _) = match &found.host {
        None => {
            // A server that hangs accepts nobody, and when enough others wait for it, this would wait for ever.
            let path = format!("/tmp/.X11-unix/X{}", found.number);
            static TRIES: Tries<UnixStream> = Tries::new();
            let socket = path.clone();
            let time = left(Instant::now(), end, "it does not answer")?;
            (Box::new(TRIES.in_time(&path, time, || UnixStream::connect(socket)).map_err(fail)?), None)
        }
        Some(host) => {
            let port = found
                .number
                .checked_add(6000)
                .ok_or_else(|| Error::NoScreen(format!("DISPLAY is {display:?}, and the number is too big")))?;
            let addresses: Vec<_> = (host.as_str(), port).to_socket_addrs().map_err(fail)?.collect();
            let connect = |address: &SocketAddr, time| Ok((TcpStream::connect_timeout(address, time)?, address.ip()));
            let (stream, address) = first(&addresses, end, connect).map_err(fail)?;
            stream.set_nodelay(true).map_err(fail)?;
            (Box::new(stream), Some(address))
        }
    };
    let file = std::env::var_os("XAUTHORITY").map(PathBuf::from);
    let file = file.or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".Xauthority")));
    let keys = file.map(|f| read_keys(&f)).unwrap_or_default();
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    Ok((stream, found.screen, login(&keys, name.trim(), found.number, peer)))
}

/// The first address that answers. Each one has its part of the time that is left, so that one that is dead leaves some for the others.
pub(crate) fn first<A, T>(addresses: &[A], end: Instant, connect: impl Fn(&A, Duration) -> std::io::Result<T>) -> std::io::Result<T> {
    let mut last = std::io::Error::from(ErrorKind::NotFound);
    for (i, address) in addresses.iter().enumerate() {
        let time = end.saturating_duration_since(Instant::now()) / (addresses.len() - i) as u32;
        if time.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        match connect(address, time) {
            Ok(done) => return Ok(done),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Does something that has no limit of its own on another thread, and waits only so long. The next one who wants the same goes on waiting
/// for that thread, so that a program that tries again and again does not fill the memory with them.
pub(crate) struct Tries<T>(Mutex<Vec<(String, Receiver<std::io::Result<T>>)>>);

impl<T: Send + 'static> Tries<T> {
    pub const fn new() -> Tries<T> {
        Tries(Mutex::new(vec![]))
    }

    pub fn in_time(&self, name: &str, time: Duration, work: impl FnOnce() -> std::io::Result<T> + Send + 'static) -> std::io::Result<T> {
        let tries = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let old = {
            let mut tries = tries();
            // What came when nobody waited is too old to be used.
            tries.retain(|(_, wait)| matches!(wait.try_recv(), Err(TryRecvError::Empty)));
            tries.iter().position(|(what, _)| what == name).map(|i| tries.swap_remove(i).1)
        };
        let wait = match old {
            Some(wait) => wait,
            None => {
                let (done, wait) = std::sync::mpsc::channel();
                std::thread::Builder::new().spawn(move || done.send(work()))?;
                wait
            }
        };
        match wait.recv_timeout(time) {
            Ok(done) => done,
            Err(e) => {
                if e == RecvTimeoutError::Timeout {
                    tries().push((name.into(), wait));
                }
                Err(ErrorKind::TimedOut.into())
            }
        }
    }
}

/// The file of the keys, or nothing. It is small, and something else than a file could go on for ever.
pub(crate) fn read_keys(path: &Path) -> Vec<u8> {
    let mut keys = vec![];
    if std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        if let Ok(file) = std::fs::File::open(path) {
            // What was read before an error is as good as a shorter file.
            let _ = file.take(1 << 20).read_to_end(&mut keys);
        }
    }
    keys
}

/// Finds the key for the server. It is a secret, so it goes only to the computer that it is for: one for this computer to a socket of it,
/// and one for an address to that address. ssh writes its key down as one for this computer and listens on an address of it, so that
/// one is also taken for such an address when there is none of its own. For this computer the name need not be right: it may have
/// another one since the user logged in.
pub(crate) fn login(mut file: &[u8], name: &str, number: u16, peer: Option<IpAddr>) -> Login {
    const INTERNET: u16 = 0;
    const INTERNET_6: u16 = 6;
    const LOCAL: u16 = 256;
    const ANY: u16 = 65_535;
    fn text<'a>(file: &mut &'a [u8]) -> Option<&'a [u8]> {
        let (len, rest) = file.split_first_chunk::<2>()?;
        let len = usize::from(u16::from_be_bytes(*len));
        *file = rest.get(len..)?;
        Some(&rest[..len])
    }
    let mut next = || {
        let (family, rest) = file.split_first_chunk::<2>()?;
        file = rest;
        Some((u16::from_be_bytes(*family), text(&mut file)?, text(&mut file)?, text(&mut file)?, text(&mut file)?))
    };
    let peer = peer.map(|peer| peer.to_canonical());
    let here = peer.is_none_or(|peer| peer.is_loopback());
    let mut best: Option<(u8, Login)> = None;
    while let Some((family, address, display, kind, secret)) = next() {
        if kind != b"MIT-MAGIC-COOKIE-1" || !(display.is_empty() || display == number.to_string().as_bytes()) {
            continue;
        }
        let score = match family {
            INTERNET if matches!(peer, Some(IpAddr::V4(peer)) if peer.octets() == address) => 4,
            INTERNET_6 if matches!(peer, Some(IpAddr::V6(peer)) if peer.octets() == address) => 4,
            LOCAL if here && address == name.as_bytes() => 3,
            ANY => 2,
            LOCAL if here => 1,
            _ => continue,
        };
        if best.as_ref().is_none_or(|(old, _)| score > *old) {
            best = Some((score, (kind.to_vec(), secret.to_vec())));
        }
    }
    best.map(|(_, login)| login).unwrap_or_default()
}
