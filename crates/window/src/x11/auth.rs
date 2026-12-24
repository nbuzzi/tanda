//! Where the X server is, from DISPLAY, and the key to it, from the file of XAUTHORITY.
use super::wire::{Login, Stream};
use crate::Error;
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::time::Duration;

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

pub(super) fn connect(patience: Duration) -> Result<(Box<dyn Stream>, usize, Login), Error> {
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
    let stream: Box<dyn Stream> = match &found.host {
        None => {
            let stream = UnixStream::connect(format!("/tmp/.X11-unix/X{}", found.number)).map_err(fail)?;
            stream.set_read_timeout(Some(patience)).and(stream.set_write_timeout(Some(patience))).map_err(fail)?;
            Box::new(stream)
        }
        Some(host) => {
            let port = found
                .number
                .checked_add(6000)
                .ok_or_else(|| Error::NoScreen(format!("DISPLAY is {display:?}, and the number is too big")))?;
            let mut last = std::io::Error::from(std::io::ErrorKind::NotFound);
            let mut addresses = (host.as_str(), port).to_socket_addrs().map_err(fail)?;
            let stream = addresses.find_map(|a| TcpStream::connect_timeout(&a, patience).map_err(|e| last = e).ok());
            let stream = stream.ok_or(last).map_err(fail)?;
            stream.set_read_timeout(Some(patience)).and(stream.set_write_timeout(Some(patience))).map_err(fail)?;
            stream.set_nodelay(true).map_err(fail)?;
            Box::new(stream)
        }
    };
    let file = std::env::var_os("XAUTHORITY").map(std::path::PathBuf::from);
    let file = file.or_else(|| Some(std::path::Path::new(&std::env::var_os("HOME")?).join(".Xauthority")));
    let keys = file.and_then(|f| std::fs::read(f).ok()).unwrap_or_default();
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    Ok((stream, found.screen, login(&keys, name.trim(), found.number)))
}

/// Finds the key for a server on this computer. When none names this computer, the first one for the number is tried: a wrong key and
/// none end in the same answer of the server.
pub(crate) fn login(mut file: &[u8], name: &str, number: u16) -> Login {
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
    let mut best: Option<(u8, Login)> = None;
    while let Some((family, address, display, kind, secret)) = next() {
        if kind != b"MIT-MAGIC-COOKIE-1" || !(display.is_empty() || display == number.to_string().as_bytes()) {
            continue;
        }
        let score = match family {
            LOCAL if address == name.as_bytes() => 2,
            ANY => 1,
            _ => 0,
        };
        if best.as_ref().is_none_or(|(old, _)| score > *old) {
            best = Some((score, (kind.to_vec(), secret.to_vec())));
        }
    }
    best.map(|(_, login)| login).unwrap_or_default()
}
