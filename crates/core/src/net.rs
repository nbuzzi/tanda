//! Where a program waits for others, as `listen` and `needs listen(...)` take it. The checker and the host read it in the same way.
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// An address of this computer and a port. 0 is any port that is free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub ip: IpAddr,
    pub port: u16,
}

const THIS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

impl Local {
    /// `8080` and `localhost:8080` are only reachable from this computer. All others need an address that is written out.
    pub fn parse(text: &str) -> Option<Local> {
        // Not `+80`, which the numbers of Rust would take
        let number = |port: &str| port.parse::<u16>().ok().filter(|_| port.bytes().all(|b| b.is_ascii_digit()));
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

#[cfg(test)]
mod tests {
    use super::*;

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
