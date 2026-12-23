//! HTTP to the hosts that are allowed, also when a server sends the request somewhere else.
use std::io::Read;
use std::time::Duration;
use tanda_core::Error;
use ureq::http::{HeaderName, HeaderValue, Method, Request, StatusCode};
use url::{Host, Url};

const HOPS: usize = 10;
const SECONDS: u64 = 30;

/// `api.github.com`, `*.example.com` for everything below it, `localhost:8080`. Without a port every port is fine.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    host: String,
    below: bool,
    port: Option<u16>,
}

impl Rule {
    /// A whole address stands for its host.
    pub fn parse(text: &str) -> Result<Rule, Error> {
        let bad = || Error::new("R011", format!("{text:?} is not a host: write it like \"api.github.com\" or \"*.example.com\""));
        if text.contains("://") {
            let (host, port) = place(&parse(text)?)?;
            return Ok(Rule { host, below: false, port: Some(port) });
        }
        let (below, name) = text.strip_prefix("*.").map_or((false, text), |rest| (true, rest));
        let (name, port) = match name.rsplit_once(':') {
            Some((name, port)) if !port.contains(']') && !name.contains(':') | name.ends_with(']') => {
                (name, Some(port.parse().map_err(|_| bad())?))
            }
            _ => (name, None),
        };
        let host = Host::parse(name).map_err(|_| bad())?.to_string();
        if host.contains('*') || (below && !matches!(Host::parse(name), Ok(Host::Domain(_)))) {
            return Err(bad());
        }
        Ok(Rule { host, below, port })
    }

    /// Does this allow everything that the other one does?
    pub fn covers(&self, other: &Rule) -> bool {
        let host = self.host == other.host && self.below == other.below || self.below && other.host.ends_with(&format!(".{}", self.host));
        host && self.port.is_none_or(|p| other.port == Some(p))
    }

    pub fn allows(&self, host: &str, port: u16) -> bool {
        let name =
            if self.below { host.strip_suffix(&*self.host).is_some_and(|h| h.len() > 1 && h.ends_with('.')) } else { host == self.host };
        name && self.port.is_none_or(|p| p == port)
    }
}

pub fn parse(text: &str) -> Result<Url, Error> {
    let bad = |why: &str| Error::new("R013", format!("{text:?} {why}"));
    let url = Url::parse(text).map_err(|e| bad(&format!("is not an address: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(bad("is not http or https"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad("has a user name before its host: use the header Authorization"));
    }
    Ok(url)
}

/// Host and port as `Rule` compares them.
pub fn place(url: &Url) -> Result<(String, u16), Error> {
    match (url.host_str(), url.port_or_known_default()) {
        (Some(host), Some(port)) => Ok((host.to_lowercase(), port)),
        _ => Err(Error::new("R013", format!("{url} has no host"))),
    }
}

pub struct Resp {
    pub status: i64,
    pub body: String,
    pub headers: Vec<(String, String)>,
}

/// What a POST sends
#[derive(Clone, Copy)]
pub struct Post<'a> {
    pub body: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
}

pub fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder().max_redirects(0).max_redirects_will_error(false).http_status_as_error(false);
    config.user_agent(concat!("tanda/", env!("CARGO_PKG_VERSION"))).build().into()
}

/// `allowed` is asked for every address, before anything is sent there.
pub fn fetch(
    agent: &ureq::Agent,
    address: &str,
    post: Option<Post>,
    allowed: &dyn Fn(&Url) -> Result<(), Error>,
    max: u64,
    time: Duration,
) -> Result<Resp, Error> {
    let fail = |url: &Url, why: String| Error::new("R013", format!("{} {url}: {why}", if post.is_some() { "POST" } else { "GET" }));
    let mut url = parse(address)?;
    let mut body = post.map(|p| p.body);
    let mut headers = vec![];
    for (name, value) in post.map_or(&[][..], |p| p.headers) {
        let own = ["host", "content-length", "transfer-encoding", "connection"];
        let parsed = (HeaderName::try_from(*name), HeaderValue::try_from(*value));
        match parsed {
            (Ok(name), Ok(value)) if !own.contains(&name.as_str()) => headers.push((name, value)),
            _ => return Err(fail(&url, format!("the header {name:?} cannot be sent"))),
        }
    }
    if body.is_some() && !headers.iter().any(|(name, _)| name == "content-type") {
        headers.push((HeaderName::from_static("content-type"), HeaderValue::from_static("text/plain; charset=utf-8")));
    }
    let end = std::time::Instant::now() + time.min(Duration::from_secs(SECONDS));
    for _ in 0..=HOPS {
        allowed(&url)?;
        let left = end.saturating_duration_since(std::time::Instant::now()).max(Duration::from_millis(1));
        let mut request = Request::builder().method(if body.is_some() { Method::POST } else { Method::GET }).uri(url.as_str());
        for (name, value) in &headers {
            request = request.header(name, value);
        }
        let sent = match body {
            Some(body) => request
                .body(body.as_bytes())
                .map_err(|e| fail(&url, e.to_string()))
                .and_then(|r| agent.run(agent.configure_request(r).timeout_global(Some(left)).build()).map_err(|e| fail(&url, why(e)))),
            None => request
                .body(())
                .map_err(|e| fail(&url, e.to_string()))
                .and_then(|r| agent.run(agent.configure_request(r).timeout_global(Some(left)).build()).map_err(|e| fail(&url, why(e)))),
        };
        let response = sent?;
        let status = response.status();
        let next = response.headers().get("location").filter(|_| [301, 302, 303, 307, 308].contains(&status.as_u16()));
        if let Some(next) = next {
            let next = next
                .to_str()
                .ok()
                .and_then(|text| url.join(text).ok())
                .ok_or_else(|| fail(&url, "it leads to an address that cannot be read".into()))?;
            let next = parse(next.as_str())?;
            if url.scheme() == "https" && next.scheme() == "http" {
                return Err(fail(&url, format!("it leads to {next}, which is not protected")));
            }
            // Other hosts do not get the headers, which may have a key.
            if place(&url)? != place(&next)? {
                headers.retain(|(name, _)| name == "content-type");
            }
            if !matches!(status, StatusCode::TEMPORARY_REDIRECT | StatusCode::PERMANENT_REDIRECT) {
                body = None;
                headers.retain(|(name, _)| name != "content-type");
            }
            url = next;
            continue;
        }
        let mut heads: Vec<(String, String)> = vec![];
        for (name, value) in response.headers() {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            match heads.iter_mut().find(|(n, _)| n == name.as_str()) {
                Some((_, all)) => all.extend([", ", &value]),
                None => heads.push((name.as_str().to_string(), value)),
            }
        }
        let mut bytes = vec![];
        response
            .into_body()
            .into_reader()
            .take(max + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| fail(&url, format!("the answer broke off: {e}")))?;
        if bytes.len() as u64 > max {
            return Err(Error::new("R009", format!("the answer of {url} is larger than {} MB", max >> 20)));
        }
        if status.as_u16() >= 400 {
            let said: String = String::from_utf8_lossy(&bytes).trim().chars().take(300).collect();
            return Err(fail(&url, format!("status {}{}{said}", status.as_u16(), if said.is_empty() { "" } else { ": " })));
        }
        let kind = heads.iter().find(|(n, _)| n == "content-type").map_or("", |(_, v)| v);
        let body = text(bytes, kind).ok_or_else(|| fail(&url, format!("the answer is not text ({kind})")))?;
        return Ok(Resp { status: status.as_u16().into(), body, headers: heads });
    }
    Err(fail(&url, format!("more than {HOPS} redirections")))
}

fn why(error: ureq::Error) -> String {
    match error {
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            "the connection was refused, nothing answers there".into()
        }
        ureq::Error::Io(e) => e.to_string(),
        error => error.to_string(),
    }
}

fn text(bytes: Vec<u8>, kind: &str) -> Option<String> {
    let bytes = match String::from_utf8(bytes) {
        Ok(text) => return Some(text),
        Err(e) => e.into_bytes(),
    };
    let latin = kind.to_lowercase().contains("iso-8859-1") && !bytes.iter().any(|b| (0x80..0xa0).contains(b));
    latin.then(|| bytes.iter().map(|b| char::from(*b)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(rule: &str, address: &str) -> bool {
        let (host, port) = place(&parse(address).unwrap()).unwrap();
        Rule::parse(rule).unwrap().allows(&host, port)
    }

    #[test]
    fn hosts_are_compared_exactly() {
        assert!(allows("api.github.com", "https://API.github.com/x"));
        assert!(allows("api.github.com", "https://api.github.com:8443/x"));
        assert!(!allows("github.com", "https://api.github.com"));
        assert!(!allows("github.com", "https://evilgithub.com"));
        assert!(!allows("github.com", "https://github.com.evil.com"));
        assert!(allows("*.example.com", "https://a.b.example.com"));
        assert!(!allows("*.example.com", "https://example.com"));
        assert!(!allows("*.example.com", "https://evilexample.com"));
        assert!(allows("localhost:81", "http://localhost:81/") && !allows("localhost:81", "http://localhost/"));
        assert!(allows("https://api.x.com/v1", "https://api.x.com/v2") && !allows("https://api.x.com/v1", "http://api.x.com/"));
        assert!(allows("127.0.0.1", "http://0x7f.1/") && allows("[::1]:80", "http://[::1]/"));
        for bad in ["", "*", "*.*.com", "a/b", "a b", "*.1.2.3.4", "x:y"] {
            assert_eq!(Rule::parse(bad).unwrap_err().code, "R011", "{bad}");
        }
    }

    #[test]
    fn refuses_other_addresses() {
        for bad in ["file:///etc/passwd", "ftp://x", "github.com", "https://github.com@evil.com/", "http://"] {
            assert_eq!(parse(bad).unwrap_err().code, "R013", "{bad}");
        }
    }

    #[test]
    fn reads_only_text() {
        assert_eq!(text("ñ".into(), "").unwrap(), "ñ");
        assert_eq!(text(vec![b'a', 0xf1], "text/html; charset=ISO-8859-1").unwrap(), "añ");
        assert!(text(vec![0xff, 0xf1], "image/png").is_none());
    }
}
