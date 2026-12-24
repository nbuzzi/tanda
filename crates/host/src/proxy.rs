//! The proxy of the environment. It is one more address that gets something, so the user has to allow it like every other one.
use tanda_core::{Effect, Error};
use ureq::{http::Uri, Agent, Proxy, ProxyProtocol};
use url::{Host, Url};

use crate::grants::not_allowed;

/// The order in which `ureq` looks, whatever the scheme of the address is.
const NAMES: [&str; 6] = ["ALL_PROXY", "all_proxy", "HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"];

/// The ways out. `ureq` itself never looks at the environment: each request is given to one of these agents.
pub struct Ways {
    direct: Agent,
    proxy: Option<Through>,
}

/// What sends a request, and the words for the proxy that is on it
pub struct Way<'a> {
    pub agent: &'a Agent,
    pub proxy: Option<String>,
}

struct Through {
    /// The variable
    name: &'static str,
    to: Result<Found, &'static str>,
    /// Goes nowhere. It only knows which hosts `no_proxy` names, by the rules of `ureq`.
    except: Option<Proxy>,
}

struct Found {
    agent: Agent,
    host: String,
    port: u16,
}

impl Ways {
    /// `get` gives the text of a variable, and "" for one that is no text.
    pub fn new(get: impl Fn(&str) -> Option<String>) -> Ways {
        let mut proxy: Option<Through> = None;
        for name in NAMES {
            let Some(text) = get(name).filter(|t| !t.trim().is_empty()) else { continue };
            let to = find(text.trim());
            // The first one that can be used, and otherwise the reason of the first one.
            if to.is_ok() || proxy.is_none() {
                let done = to.is_ok();
                proxy = Some(Through { name, to, except: None });
                if done {
                    break;
                }
            }
        }
        if let Some(proxy) = &mut proxy {
            let names = get("NO_PROXY").or_else(|| get("no_proxy")).unwrap_or_default();
            let all = names.split(',').fold(Proxy::builder(ProxyProtocol::Http), |all, name| all.no_proxy(name.trim()));
            proxy.except = all.build().ok();
        }
        Ways { direct: agent(None), proxy }
    }

    pub fn of_environment() -> Ways {
        Ways::new(|name| std::env::var_os(name).map(|v| v.into_string().unwrap_or_else(|_| "?".into())))
    }

    /// The agent for this address, which `allows` answers for host and port of a proxy. The text of the variable is in no message: it may
    /// have a password.
    pub fn to(&self, url: &Url, allows: impl Fn(&str, u16) -> bool) -> Result<Way<'_>, Error> {
        let direct = Way { agent: &self.direct, proxy: None };
        let Some(proxy) = &self.proxy else { return Ok(direct) };
        let except = |all: &Proxy| url.as_str().parse::<Uri>().is_ok_and(|uri| all.is_no_proxy(&uri));
        if proxy.except.as_ref().is_some_and(except) {
            return Ok(direct);
        }
        let (target, name) = (url.host_str().unwrap_or_default(), proxy.name);
        match &proxy.to {
            Ok(Found { agent, host, port }) if allows(host, *port) => {
                Ok(Way { agent, proxy: Some(format!("the proxy {host}:{port} of {name}")) })
            }
            Ok(Found { host, port, .. }) => {
                let msg = format!("cannot reach {target} through the proxy {host}:{port} of {name}: the user has not allowed it");
                Err(not_allowed(msg, Effect::Net, &format!("{host}:{port}")))
            }
            Err(why) => Err(Error::new("R013", format!("cannot reach {target}: {name} {why}. A host in no_proxy is reached without it"))),
        }
    }
}

fn find(text: &str) -> Result<Found, &'static str> {
    let unread = "is not an address of a proxy that can be read, such as http://localhost:3128";
    // A password with one of these in it ends the host too early. What is taken for the host would be a part of the name or password.
    let rest = text.split_once("://").map_or(text, |(_, rest)| rest);
    let (place, after) = rest.split_at(rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len()));
    if after.contains('@') {
        return Err("has a name or password with a character that has to be written with %, such as %2F for /");
    }
    let proxy = Proxy::new(text).map_err(|_| unread)?;
    let scheme = match proxy.protocol() {
        ProxyProtocol::Http => "http",
        ProxyProtocol::Https => "https",
        _ => return Err("is a SOCKS proxy, and only http and https ones can be used"),
    };
    let (secret, place) = place.rsplit_once('@').map_or(("", place), |(secret, place)| (secret, place));
    // For `ureq` a port that is no port is the usual one, which nobody wrote.
    let digits = place.strip_prefix(proxy.host()).ok_or(unread)?;
    let is_port = |text: &str| text.bytes().all(|b| b.is_ascii_digit()) && text.parse::<u16>().is_ok_and(|port| port > 0);
    if !digits.is_empty() && !digits.strip_prefix(':').is_some_and(is_port) {
        return Err(unread);
    }
    let host = Host::parse(proxy.host()).map_err(|_| unread)?.to_string();
    let port = proxy.port();
    // Exactly the host that the user is asked for: `127.0.0.1.` would be looked up as a name.
    let at = if secret.is_empty() { "" } else { "@" };
    let proxy = Proxy::new(&format!("{scheme}://{secret}{at}{host}:{port}")).map_err(|_| unread)?;
    Ok(Found { agent: agent(Some(proxy)), host, port })
}

fn agent(proxy: Option<Proxy>) -> Agent {
    let config = Agent::config_builder().max_redirects(0).max_redirects_will_error(false).http_status_as_error(false).proxy(proxy);
    config.user_agent(concat!("tanda/", env!("CARGO_PKG_VERSION"))).build().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a request goes: "direct", the host and port of the proxy, or the message
    fn way(set: &[(&str, &str)], url: &str) -> String {
        let ways = Ways::new(|name| set.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()));
        let asked = std::cell::RefCell::new(String::new());
        let way = ways.to(&Url::parse(url).unwrap(), |host, port| {
            *asked.borrow_mut() = format!("{host}:{port}");
            true
        });
        match way {
            Ok(way) => {
                // What was asked for is what the agent uses.
                let used = way.agent.config().proxy().map(|p| format!("{}:{}", p.host(), p.port())).unwrap_or_default();
                assert_eq!((used.is_empty(), &used), (way.proxy.is_none(), &*asked.borrow()));
                if asked.borrow().is_empty() {
                    "direct".into()
                } else {
                    asked.into_inner()
                }
            }
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn finds_the_proxy_that_is_used() {
        let all: Vec<(&str, String)> = NAMES.iter().enumerate().map(|(i, name)| (*name, format!("http://p{i}:3128"))).collect();
        let all: Vec<(&str, &str)> = all.iter().map(|(n, v)| (*n, v.as_str())).collect();
        for i in 0..NAMES.len() {
            for url in ["http://a.com/", "https://a.com/"] {
                assert_eq!(way(&all[i..], url), format!("p{i}:3128"));
                assert_eq!(way(&all[i..=i], url), format!("p{i}:3128"));
            }
        }
        assert_eq!(way(&[], "http://a.com/"), "direct");
        assert_eq!(way(&[("ALL_PROXY", " "), ("http_proxy", "")], "http://a.com/"), "direct");
        for (text, want) in [
            ("http://P.Example.com", "p.example.com:80"),
            ("https://p", "p:443"),
            ("p:8080", "p:8080"),
            ("http://[::1]:81/", "[::1]:81"),
            ("http://0x7f.1:81", "127.0.0.1:81"),
            ("http://127.0.0.1.:81", "127.0.0.1:81"),
            ("http://p.:81", "p.:81"),
            ("http://p:65535/x", "p:65535"),
            ("http://p:1", "p:1"),
            ("http://ana:pa%2Fss@p:81", "p:81"),
            ("http://allowed.com@p:81", "p:81"),
        ] {
            assert_eq!(way(&[("http_proxy", text)], "https://a.com/"), want, "{text}");
        }
        // One that can be used comes before one that cannot.
        assert_eq!(way(&[("ALL_PROXY", "socks5://s:1080"), ("http_proxy", "http://p:81")], "http://a.com/"), "p:81");
    }

    #[test]
    fn a_port_that_is_none_is_not_the_usual_one() {
        for port in ["99999", "65536", "0", "", "x", "+80", "-1", "80x", "80:81"] {
            for text in [format!("http://127.0.0.1:{port}"), format!("https://ana:secret@p:{port}/"), format!("[::1]:{port}")] {
                let error = way(&[("http_proxy", &text)], "http://a.com/");
                assert!(error.contains("R013") && error.contains("can be read") && !error.contains("secret"), "{text}: {error}");
            }
        }
        assert_eq!(way(&[("ALL_PROXY", "http://p:99999"), ("http_proxy", "http://q:81")], "http://a.com/"), "q:81");
    }

    #[test]
    fn a_name_and_password_stay_with_the_proxy() {
        let find = |text: &str| find(text).ok().unwrap().agent.config().proxy().cloned().unwrap();
        let proxy = find("http://ana:pa%2Fss%40@P.com.:81/x");
        assert_eq!((proxy.username(), proxy.password(), proxy.host()), (Some("ana"), Some("pa/ss@"), "p.com."));
        assert_eq!(find("https://p").protocol(), ProxyProtocol::Https);
    }

    #[test]
    fn no_proxy_keeps_its_meaning() {
        let with = |names: &str, url: &str| way(&[("http_proxy", "http://p:81"), ("no_proxy", names)], url);
        for (names, url) in [
            ("a.com", "http://a.com/"),
            ("b.com, A.com", "https://a.com:8443/x"),
            (".a.com", "http://x.a.com/"),
            ("*.a.com", "http://x.a.com/"),
            ("10.0.*", "http://10.0.1.2/"),
            ("*", "http://a.com/"),
            ("[::1]", "http://[::1]/"),
        ] {
            assert_eq!(with(names, url), "direct", "{names}");
        }
        for (names, url) in [
            ("", "http://a.com/"),
            (",", "http://a.com/"),
            ("a.com", "http://xa.com/"),
            (".a.com", "http://a.com/"),
            ("a.com:80", "http://a.com/"),
            ("10.0.0.0/8", "http://10.0.0.1/"),
            ("::1", "http://[::1]/"),
        ] {
            assert_eq!(with(names, url), "p:81", "{names}");
        }
        let both = [("http_proxy", "http://p:81"), ("NO_PROXY", ""), ("no_proxy", "a.com")];
        assert_eq!(way(&both, "http://a.com/"), "p:81", "NO_PROXY comes first");
        assert_eq!(way(&[("http_proxy", "socks5://p"), ("no_proxy", "a.com")], "http://a.com/"), "direct");
    }

    #[test]
    fn no_message_has_what_is_secret() {
        for text in [
            "http://ana:secret@p:81",
            "http://ana:1234/secret@p:81",
            "http://ana:12#secret@p:81",
            "http://ana:12?secret@p:81",
            "ana:12/secret@p:81",
            "http://ana:sec ret@p:81",
            "socks5://ana:secret@p:81",
            "ftp://ana:secret@p:81",
            "http://ana:secret@",
            "http://ana:secret%ff@p:81",
            "secret",
        ] {
            let ways = Ways::new(|name| (name == "HTTPS_PROXY").then(|| text.to_string()));
            let error = ways.to(&Url::parse("http://a.com/").unwrap(), |_, _| false).err().unwrap().to_string();
            let named = text == "secret";
            assert!(error.contains("HTTPS_PROXY") && !error.contains("ana") && !error.contains("1234"), "{text}: {error}");
            assert_eq!(error.contains("secret"), named, "{text}: {error}");
        }
    }
}
