//! Where a program waits for others, as `listen` and `needs listen(...)` take it, and whom it reaches, as `connect` and `needs net(...)` do.
//! The checker and the host read it in the same way.
/// The header with which `http_file` tells the server which file to send. It begins with `file_mark` and never goes out.
pub const FILE_HEADER: &str = "tanda-file";

/// Another one in each process, so that a header that somebody else wrote never names a file.
pub fn file_mark() -> &'static str {
    use std::hash::{BuildHasher, RandomState};
    static MARK: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MARK.get_or_init(|| format!("{:016x}{:016x} ", RandomState::new().hash_one(1), RandomState::new().hash_one(2)))
}

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
pub use url::Host;
use url::Url;

/// A port. Not `+80`, which the numbers of Rust would take
fn number(port: &str) -> Option<u16> {
    port.parse().ok().filter(|_| port.bytes().all(|b| b.is_ascii_digit()))
}

/// An address of this computer and a port. 0 is any port that is free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub ip: IpAddr,
    pub port: u16,
}

/// Is this an address that a browser opens as a page, with a host?
pub fn is_web(text: &str) -> bool {
    Url::parse(text).is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
}

const THIS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

impl Local {
    /// `8080` and `localhost:8080` are only reachable from this computer. All others need an address that is written out.
    pub fn parse(text: &str) -> Option<Local> {
        if let Some(port) = number(text) {
            return Some(Local { ip: THIS, port });
        }
        let (host, port) = text.rsplit_once(':')?;
        let port = number(port)?;
        if host.eq_ignore_ascii_case("localhost") {
            return Some(Local { ip: THIS, port });
        }
        let ip = match host.strip_prefix('[') {
            Some(rest) => IpAddr::V6(rest.strip_suffix(']')?.parse().ok()?),
            None => IpAddr::V4(host.parse().ok()?),
        };
        // `[::ffff:0.0.0.0]` is 0.0.0.0, and has to be seen as that.
        Some(Local { ip: ip.to_canonical(), port })
    }

    /// Does this allow the other one? Who may be reached by everybody may also be reached by fewer.
    pub fn covers(&self, other: &Local) -> bool {
        let wider = self.ip.is_unspecified() && (self.ip.is_ipv6() || other.ip.is_ipv4());
        self.port == other.port && (self.ip == other.ip || wider)
    }
}

/// The shortest form that `parse` takes
impl fmt::Display for Local {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.ip {
            THIS => write!(f, "{}", self.port),
            ip => write!(f, "{}", SocketAddr::new(ip, self.port)),
        }
    }
}

/// The name or address of a computer, in the one form in which all are compared: `127.1` is `127.0.0.1`, and `ñ.com` is `xn--ida.com`.
pub fn host(name: &str) -> Option<Host> {
    Host::parse(name).ok().filter(|_| !name.contains('*'))
}

/// `example.com:80`, as `connect` takes it, or what is wrong with it
pub fn remote(text: &str) -> Result<(Host, u16), &'static str> {
    if text.contains("://") {
        return Err("is the address of a page");
    }
    let (name, port) = text.rsplit_once(':').filter(|(name, _)| !name.starts_with('[') || name.ends_with(']')).ok_or("has no port")?;
    if name.contains(':') && !name.starts_with('[') {
        return Err("needs brackets around its IPv6 address");
    }
    let port = number(port).filter(|p| *p > 0).ok_or("has no port from 1 to 65535")?;
    Ok((host(name).ok_or("is not an address")?, port))
}

/// Who may be reached: `api.github.com`, `*.example.com` for everything below it, `localhost:8080`. Without a port every port is fine.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    host: String,
    below: bool,
    port: Option<u16>,
}

/// As the option and `needs` take it
impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}{}", if self.below { "*." } else { "" }, self.host)?;
        self.port.map_or(Ok(()), |port| write!(f, ":{port}"))
    }
}

impl Rule {
    /// A whole address stands for its host and its port.
    pub fn parse(text: &str) -> Option<Rule> {
        if text.contains("://") {
            let url = Url::parse(text).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
            return Some(Rule { host: url.host_str()?.to_lowercase(), below: false, port: Some(url.port_or_known_default()?) });
        }
        let (below, name) = text.strip_prefix("*.").map_or((false, text), |rest| (true, rest));
        let (name, port) = match name.rsplit_once(':') {
            Some((name, port)) if !port.contains(']') && !name.contains(':') | name.ends_with(']') => (name, Some(number(port)?)),
            _ => (name, None),
        };
        let host = host(name).filter(|host| !below || matches!(host, Host::Domain(_)))?.to_string();
        (!host.contains('*')).then_some(Rule { host, below, port })
    }

    fn has_host(&self, other: &Rule) -> bool {
        self.host == other.host && self.below == other.below || self.below && other.host.ends_with(&format!(".{}", self.host))
    }

    /// Does this allow everything that the other one does?
    pub fn covers(&self, other: &Rule) -> bool {
        self.has_host(other) && self.port.is_none_or(|p| other.port == Some(p))
    }

    /// Can it allow the other one, whose port may be unknown? For the checker, which only refuses what is sure to be wrong.
    pub fn may_cover(&self, other: &Rule) -> bool {
        self.has_host(other) && self.port.is_none_or(|p| other.port.is_none_or(|other| other == p))
    }

    pub fn allows(&self, host: &str, port: u16) -> bool {
        let name =
            if self.below { host.strip_suffix(&*self.host).is_some_and(|h| h.len() > 1 && h.ends_with('.')) } else { host == self.host };
        name && self.port.is_none_or(|p| p == port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_has_one_form() {
        for (text, is) in [
            ("127.1:09", "127.0.0.1:9"),
            ("0x7f000001:9", "127.0.0.1:9"),
            ("[0:0::1]:9", "[::1]:9"),
            ("Ñandú.example:9", "xn--and-6ma2c.example:9"),
        ] {
            let (host, port) = remote(text).unwrap();
            assert_eq!(format!("{host}:{port}"), is);
            assert_eq!(Rule::parse(text).unwrap().to_string(), is);
            assert!(Rule::parse(is).unwrap().allows(&host.to_string(), port));
        }
        for bad in ["a:+9", "a:0", "a:65536", "a", ":9", "::1:9", "http://a:9", "*.a:9", ""] {
            assert!(remote(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_the_checker_lets_through_is_never_less_than_what_is_allowed() {
        let all = ["a.com", "a.com:80", "a.com:81", "http://a.com/x", "*.a.com", "b.a.com:80", "*.b.a.com", "xa.com", "127.1", "[::1]:80"];
        let rules = all.map(|text| Rule::parse(text).unwrap());
        for a in &rules {
            for b in &rules {
                assert!(!a.covers(b) || a.may_cover(b), "{a} {b}");
                let sure = b.port.is_some();
                assert!(!sure || a.covers(b) == a.may_cover(b), "{a} {b}");
            }
        }
    }

    fn shown(text: &str) -> String {
        Local::parse(text).map_or("-".into(), |l| l.to_string())
    }

    #[test]
    fn a_port_alone_is_this_computer() {
        for text in ["8080", "127.0.0.1:8080", "localhost:8080", "LocalHost:8080", "[::ffff:127.0.0.1]:8080", "08080"] {
            assert_eq!(shown(text), "8080", "{text}");
        }
        assert_eq!(shown("0"), "0");
        for text in ["0.0.0.0:80", "[::]:80", "[::1]:80", "192.168.1.2:65535"] {
            assert_eq!(shown(text), text);
        }
        assert_eq!(shown("[::ffff:0.0.0.0]:80"), "0.0.0.0:80");
        for bad in [
            "",
            " ",
            "-1",
            "+80",
            "65536",
            "80 ",
            ":80",
            "*:80",
            "0:80",
            "0x7f.1:80",
            "127.1:80",
            "example.com:80",
            "::1:80",
            "::80",
            "[::1]",
            "[::1]80",
            "[1.2.3.4]:80",
            "http://localhost:80",
            "127.0.0.1",
            "127.0.0.1:",
            "127.0.0.1:+80",
            "٣",
            "[fe80::1%1]:80",
        ] {
            assert_eq!(shown(bad), "-", "{bad:?}");
        }
    }

    #[test]
    fn a_wider_address_covers_a_narrower_one() {
        let covers = |a: &str, b: &str| Local::parse(a).unwrap().covers(&Local::parse(b).unwrap());
        assert!(covers("80", "localhost:80") && covers("0.0.0.0:80", "80") && covers("[::]:80", "80") && covers("[::]:80", "[::1]:80"));
        for (a, b) in [
            ("80", "81"),
            ("0", "80"),
            ("80", "0"),
            ("80", "0.0.0.0:80"),
            ("80", "[::1]:80"),
            ("0.0.0.0:80", "[::1]:80"),
            ("[::1]:80", "[::]:80"),
        ] {
            assert!(!covers(a, b), "{a} {b}");
        }
    }
}
