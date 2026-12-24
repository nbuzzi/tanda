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
    pub fn to(&self, url: &Url, allows: impl Fn(&str, u16) -> bool) -> Result<&Agent, Error> {
        let Some(proxy) = &self.proxy else { return Ok(&self.direct) };
        let except = |all: &Proxy| url.as_str().parse::<Uri>().is_ok_and(|uri| all.is_no_proxy(&uri));
        if proxy.except.as_ref().is_some_and(except) {
            return Ok(&self.direct);
        }
        let (target, name) = (url.host_str().unwrap_or_default(), proxy.name);
        match &proxy.to {
            Ok(Found { agent, host, port }) if allows(host, *port) => Ok(agent),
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
    if rest.split_once(['/', '?', '#', '\\']).is_some_and(|(_, after)| after.contains('@')) {
        return Err("has a name or password with a character that has to be written with %, such as %2F for /");
    }
    let proxy = Proxy::new(text).map_err(|_| unread)?;
    if !matches!(proxy.protocol(), ProxyProtocol::Http | ProxyProtocol::Https) {
        return Err("is a SOCKS proxy, and only http and https ones can be used");
    }
    let host = Host::parse(proxy.host()).map_err(|_| unread)?.to_string();
    let port = proxy.port();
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
            Ok(agent) => {
                // What was asked for is what the agent uses.
                let used = agent.config().proxy().map(|p| (p.host().to_lowercase(), p.port()));
                assert_eq!(used.is_some(), !asked.borrow().is_empty());
                assert!(used.is_none_or(|(_, port)| asked.borrow().ends_with(&format!(":{port}"))));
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
            ("http://ana:pa%2Fss@p:81", "p:81"),
            ("http://allowed.com@p:81", "p:81"),
        ] {
            assert_eq!(way(&[("http_proxy", text)], "https://a.com/"), want, "{text}");
        }
        // One that can be used comes before one that cannot.
        assert_eq!(way(&[("ALL_PROXY", "socks5://s:1080"), ("http_proxy", "http://p:81")], "http://a.com/"), "p:81");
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
        ] {
            assert_eq!(with(names, url), "direct", "{names}");
        }
        for (names, url) in [("", "http://a.com/"), (",", "http://a.com/"), ("a.com", "http://xa.com/"), (".a.com", "http://a.com/")] {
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
            let error = ways.to(&Url::parse("http://a.com/").unwrap(), |_, _| false).unwrap_err().to_string();
            let named = text == "secret";
            assert!(error.contains("HTTPS_PROXY") && !error.contains("ana") && !error.contains("1234"), "{text}: {error}");
            assert_eq!(error.contains("secret"), named, "{text}: {error}");
        }
    }
}
