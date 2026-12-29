//! `postgres://user:password@host:5432/database?sslmode=verify-full`
use tanda_core::Error;

/// How the connection is protected
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Safety {
    /// Not at all. What is sent can be read and changed on its way.
    Off,
    /// Encrypted, and nobody looks at who is on the other side
    Encrypted,
    /// Encrypted, and the other side proves that it is this host
    Verified,
}

#[derive(Clone)]
pub struct Address {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Option<String>,
    pub database: String,
    pub safety: Safety,
    /// The file with the certificates that are trusted, instead of the usual ones
    pub roots: Option<String>,
}

fn bad(why: &str) -> Error {
    // The address may have a password in it, so no message shows it.
    Error::new("R013", format!("the address of the database {why}: write postgres://user:password@host:5432/database"))
}

/// `%40` as `@`
fn decoded(text: &str) -> Result<String, Error> {
    let (mut out, bytes, mut i) = (vec![], text.as_bytes(), 0);
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
            out.push(hex.ok_or_else(|| bad("has a % that is not followed by two digits"))?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok().filter(|s| !s.contains('\0')).ok_or_else(|| bad("has a character that is not text"))
}

/// Is this computer meant? Then nobody is between.
pub fn is_here(host: &str) -> bool {
    host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

impl Address {
    pub fn parse(text: &str) -> Result<Address, Error> {
        let rest = text.strip_prefix("postgres://").or_else(|| text.strip_prefix("postgresql://"));
        let rest = rest.ok_or_else(|| bad("does not begin with postgres://"))?;
        let (rest, options) = rest.split_once('?').unwrap_or((rest, ""));
        let (place, database) = rest.split_once('/').unwrap_or((rest, ""));
        let (login, place) = place.rsplit_once('@').ok_or_else(|| bad("has no user"))?;
        let (user, password) = match login.split_once(':') {
            Some((user, password)) => (user, Some(decoded(password)?)),
            None => (login, None),
        };
        let user = decoded(user)?;
        let (host, port) = match place.strip_prefix('[') {
            Some(v6) => {
                let (host, port) = v6.split_once(']').ok_or_else(|| bad("has a [ without ]"))?;
                (host, port.strip_prefix(':'))
            }
            None => place.split_once(':').map_or((place, None), |(host, port)| (host, Some(port))),
        };
        let port = port.filter(|p| !p.is_empty()).map_or(Ok(5432), |p| p.parse().map_err(|_| bad("has a port that is not a number")))?;
        if host.is_empty() || user.is_empty() {
            return Err(bad(if host.is_empty() { "has no host" } else { "has no user" }));
        }
        let host = decoded(host)?.to_lowercase();
        let mut safety = if is_here(&host) { Safety::Off } else { Safety::Verified };
        let mut roots = None;
        for option in options.split('&').filter(|o| !o.is_empty()) {
            let (name, value) = option.split_once('=').unwrap_or((option, ""));
            match name {
                "sslmode" => {
                    safety = match value {
                        "disable" => Safety::Off,
                        "require" => Safety::Encrypted,
                        "verify-full" => Safety::Verified,
                        _ => return Err(bad("has another sslmode than disable, require or verify-full")),
                    }
                }
                "sslrootcert" => roots = Some(decoded(value)?).filter(|file| file != "system"),
                // Said by many providers, and nothing that changes what a program does
                "application_name" | "channel_binding" | "target_session_attrs" | "connect_timeout" => {}
                _ => return Err(bad(&format!("has the option {name:?}, and only sslmode and sslrootcert are known"))),
            }
        }
        let database = Some(decoded(database)?).filter(|d| !d.is_empty()).unwrap_or_else(|| user.clone());
        Ok(Address { host, port, user, password, database, safety, roots })
    }

    /// For messages: without the password, and without the user
    pub fn shown(&self) -> String {
        format!("{} on {}:{}", self.database, self.host, self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_addresses() {
        let a = Address::parse("postgres://ana:p%40ss%3A@db.example.com/shop?sslmode=require").unwrap();
        assert_eq!(
            (&*a.host, a.port, &*a.user, a.password.as_deref(), &*a.database),
            ("db.example.com", 5432, "ana", Some("p@ss:"), "shop")
        );
        assert_eq!((a.safety, a.shown()), (Safety::Encrypted, "shop on db.example.com:5432".to_string()));
        let a = Address::parse("postgresql://ana@[::1]:6000").unwrap();
        assert_eq!((&*a.host, a.port, a.password, &*a.database, a.safety), ("::1", 6000, None, "ana", Safety::Off));
        assert_eq!(Address::parse("postgres://a@DB.example.com/x").unwrap().safety, Safety::Verified);
        assert_eq!(Address::parse("postgres://a@127.0.0.1/x").unwrap().safety, Safety::Off);
        for wrong in [
            "mysql://a@b/c",
            "postgres://b/c",
            "postgres://a@/c",
            "postgres://a:secret@b:x/c",
            "postgres://a:secret%4@b/c",
            "postgres://a:secret@b/c?sslmode=prefer",
            "postgres://a:secret@b/c?x=1",
            "postgres://:secret@b/c",
        ] {
            let e = Address::parse(wrong).err().unwrap_or_else(|| panic!("{wrong}"));
            assert!(e.code == "R013" && !e.msg.contains("secret"), "{e}");
        }
    }
}
