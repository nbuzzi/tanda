//! HTTP to the hosts that are allowed, also when a server sends the request somewhere else.
use std::io::Read;
use std::time::Duration;
use tanda_core::net::Rule;

use crate::{proxy::Way, socket};
use tanda_core::Error;
pub use ureq::http::Method;
use ureq::http::{HeaderName, HeaderValue, Request};
use url::Url;

const HOPS: usize = 10;
/// For one request, also when the run has no limit of time
const SECONDS: Duration = Duration::from_secs(30);

/// A host or a whole address, as the option and `needs` take it
pub fn rule(text: &str) -> Result<Rule, Error> {
    if text.contains("://") {
        parse(text)?;
    }
    let bad = || Error::new("R011", format!("{text:?} is not a host: write it like \"api.github.com\" or \"*.example.com\""));
    Rule::parse(text).ok_or_else(bad)
}

pub fn parse(text: &str) -> Result<Url, Error> {
    let bad = |why: &str| Error::new("R013", format!("{text:?} {why}"));
    let no_host = "has no host: it stands after the two slashes, as in http://localhost:8080/path";
    if lacks_host(text) {
        return Err(bad(no_host));
    }
    let url = Url::parse(text).map_err(|e| match e {
        url::ParseError::EmptyHost => bad(no_host),
        e => bad(&format!("is not an address: {e}")),
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(bad("is not http or https"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad("has a user name before its host: use the header Authorization"));
    }
    Ok(url)
}

/// The rules for addresses would take `healthz` in `http:///healthz` as the host, because browsers do. Here it is a variable that was empty.
fn lacks_host(text: &str) -> bool {
    // What the rules skip, too
    let text: String = text.trim_start_matches(|c: char| c <= ' ').chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let Some((scheme, rest)) = text.split_once(':') else { return false };
    let slash = |c: char| matches!(c, '/' | '\\');
    let mut rest = rest.chars();
    let two = rest.next().is_some_and(slash) && rest.next().is_some_and(slash);
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) && !(two && rest.next().is_some_and(|c| !slash(c)))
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

/// What is sent
pub struct Ask<'a> {
    pub method: Method,
    pub body: Option<&'a str>,
    pub headers: &'a [(&'a str, &'a str)],
    /// A status of 400 or more is an answer as any other.
    pub any_status: bool,
    /// An answer that leads elsewhere is an error, because what is sent is for this address alone.
    pub only_here: bool,
}

const METHODS: [Method; 7] = [Method::GET, Method::HEAD, Method::POST, Method::PUT, Method::PATCH, Method::DELETE, Method::OPTIONS];

/// Methods have upper and lower case, and servers do not know `get`.
pub fn method(name: &str) -> Result<Method, Error> {
    METHODS.into_iter().find(|m| m.as_str() == name).ok_or_else(|| {
        let all: Vec<String> = METHODS.iter().map(Method::to_string).collect();
        Error::new("R013", format!("{name:?} is not a method of request: there are {}", all.join(", ")))
    })
}

/// The method after a redirection, and whether the body is sent again: RFC 9110, section 15.4. A POST that becomes GET after 301 and 302
/// is what the standard allows and everybody does. The other methods stay as they are, and so does everything after 307 and 308.
fn redirected(status: u16, method: &Method) -> (Method, bool) {
    match status {
        303 if *method == Method::HEAD => (Method::HEAD, false),
        303 => (Method::GET, false),
        301 | 302 if *method == Method::POST => (Method::GET, false),
        _ => (method.clone(), true),
    }
}

/// Where a redirection leads, if it may be followed.
fn leads(url: &Url, location: &HeaderValue) -> Result<Url, String> {
    let next = location.to_str().ok().and_then(|text| url.join(text).ok()).ok_or("it leads to an address that cannot be read")?;
    let next = parse(next.as_str()).map_err(|e| format!("it leads to an address that cannot be used: {}", e.msg))?;
    if url.scheme() == "https" && next.scheme() == "http" {
        return Err(format!("it leads to {next}, which is not protected"));
    }
    Ok(next)
}

/// `way` is asked for every address, before anything is sent, and gives what sends it when that is allowed.
pub fn fetch<'a>(
    address: &str,
    ask: Ask,
    way: &dyn Fn(&Url) -> Result<Way<'a>, Error>,
    max: u64,
    time: Option<Duration>,
) -> Result<Resp, Error> {
    let Ask { mut method, mut body, headers: given, any_status, only_here } = ask;
    let fail = |method: &Method, url: &Url, why: String| Error::new("R013", format!("{method} {url}: {why}"));
    let mut url = parse(address)?;
    if method == Method::HEAD && body.is_some() {
        return Err(fail(&method, &url, "HEAD sends no body, so it has to be \"\"".into()));
    }
    let mut headers = vec![];
    for (name, value) in given {
        let own = ["host", "content-length", "transfer-encoding", "connection"];
        let parsed = (HeaderName::try_from(*name), HeaderValue::try_from(*value));
        match parsed {
            (Ok(name), Ok(value)) if !own.contains(&name.as_str()) => headers.push((name, value)),
            _ => return Err(fail(&method, &url, format!("the header {name:?} cannot be sent"))),
        }
    }
    if body.is_some() && !headers.iter().any(|(name, _)| name == "content-type") {
        headers.push((HeaderName::from_static("content-type"), HeaderValue::from_static("text/plain; charset=utf-8")));
    }
    let end = std::time::Instant::now() + time.map_or(SECONDS, |time| time.min(SECONDS));
    let mut from: Option<Url> = None;
    for _ in 0..=HOPS {
        let way = way(&url).map_err(|e| match &from {
            Some(from) => Error::new(e.code, format!("{from} leads elsewhere: {}", e.msg)),
            None => e,
        })?;
        let left = end.saturating_duration_since(std::time::Instant::now()).max(Duration::from_millis(1));
        let mut request = Request::builder().method(&method).uri(url.as_str());
        for (name, value) in &headers {
            request = request.header(name, value);
        }
        // These say that they have no body, and the others do not speak of it.
        let empty = [Method::POST, Method::PUT, Method::PATCH].contains(&method).then_some("");
        let sent = match body.or(empty) {
            Some(body) => send(&way, request.body(body.as_bytes()), left),
            None => send(&way, request.body(()), left),
        };
        let response = sent.map_err(|why| fail(&method, &url, why))?;
        let status = response.status().as_u16();
        let next = response.headers().get("location").filter(|_| [301, 302, 303, 307, 308].contains(&status));
        if let Some(next) = next {
            if only_here {
                return Err(fail(&method, &url, format!("it leads elsewhere, with status {status}")));
            }
            let next = leads(&url, next).map_err(|why| fail(&method, &url, why))?;
            let (then, again) = redirected(status, &method);
            method = then;
            if !again {
                body = None;
                headers.retain(|(name, _)| !name.as_str().starts_with("content-"));
            }
            // Other hosts do not get the headers, which may have a key.
            if place(&url)? != place(&next)? {
                headers.retain(|(name, _)| name == "content-type");
            }
            from = Some(std::mem::replace(&mut url, next));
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
            .map_err(|e| fail(&method, &url, format!("the answer broke off: {}", socket::reason(&e))))?;
        if bytes.len() as u64 > max {
            return Err(fail(&method, &url, format!("the answer is larger than {} MB", max >> 20)));
        }
        if status >= 400 && !any_status {
            let said: String = String::from_utf8_lossy(&bytes).trim().chars().take(300).collect();
            return Err(fail(&method, &url, format!("status {status}{}{said}", if said.is_empty() { "" } else { ": " })));
        }
        let kind = heads.iter().find(|(n, _)| n == "content-type").map_or("", |(_, v)| v);
        let body = text(bytes, kind).ok_or_else(|| {
            let status = if status >= 400 { format!("status {status}, and ") } else { String::new() };
            fail(&method, &url, format!("{status}the answer is not text ({kind})"))
        })?;
        return Ok(Resp { status: status.into(), body, headers: heads });
    }
    Err(fail(&method, &url, format!("more than {HOPS} redirections")))
}

fn send<B: ureq::AsSendBody>(
    way: &Way,
    request: Result<Request<B>, ureq::http::Error>,
    left: Duration,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    let request = way.agent.configure_request(request.map_err(|e| e.to_string())?).timeout_global(Some(left));
    let Some(proxy) = &way.proxy else { return way.agent.run(request.build()).map_err(why) };
    // Ends just before the other one, so that the error tells whether the proxy or what is behind it did not answer.
    let connect = left.saturating_sub(Duration::from_millis(10)).max(Duration::from_millis(1));
    way.agent.run(request.timeout_connect(Some(connect)).build()).map_err(|error| match error {
        ureq::Error::ConnectProxyFailed(why) => format!("{proxy}: {why}"),
        error if is_of_proxy(&error) => format!("{proxy}: {}", why(error)),
        error => format!("through {proxy}: {}", why(error)),
    })
}

/// Only the proxy is looked up and connected to. What comes later may be the fault of the server behind it.
fn is_of_proxy(error: &ureq::Error) -> bool {
    use std::io::ErrorKind::*;
    match error {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Timeout(ureq::Timeout::Connect) => true,
        ureq::Error::Io(e) => {
            no_name(e) || matches!(e.kind(), ConnectionRefused | HostUnreachable | NetworkUnreachable | AddrNotAvailable | TimedOut)
        }
        _ => false,
    }
}

fn why(error: ureq::Error) -> String {
    match error {
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            "the connection was refused, nothing answers there".into()
        }
        ureq::Error::HostNotFound => socket::NO_NAME.into(),
        ureq::Error::Io(e) if no_name(&e) => socket::NO_NAME.into(),
        ureq::Error::Io(e) => socket::reason(&e),
        error => error.to_string(),
    }
}

/// Did the search for a name end with this error? Unix has no number for it, and only the beginning of the text is always the same.
fn no_name(e: &std::io::Error) -> bool {
    // WSAHOST_NOT_FOUND and the three that follow it
    let of_windows = cfg!(windows) && e.raw_os_error().is_some_and(|code| (11001..=11004).contains(&code));
    of_windows || cfg!(unix) && e.raw_os_error().is_none() && e.to_string().starts_with("failed to lookup address information")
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
        super::rule(rule).unwrap().allows(&host, port)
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
            assert_eq!(super::rule(bad).unwrap_err().code, "R011", "{bad}");
        }
    }

    #[test]
    fn refuses_other_addresses() {
        for bad in ["file:///etc/passwd", "ftp://x", "github.com", "https://github.com@evil.com/", "http://", "http:///x"] {
            assert_eq!(parse(bad).unwrap_err().code, "R013", "{bad}");
        }
    }

    #[test]
    fn a_redirection_never_loses_its_protection() {
        let leads = |from: &str, to: &str| leads(&parse(from).unwrap(), &HeaderValue::from_str(to).unwrap()).map(|u| u.to_string());
        assert_eq!(leads("https://a.com/x/y", "z").unwrap(), "https://a.com/x/z");
        assert_eq!(leads("https://a.com/x", "//b.com/y").unwrap(), "https://b.com/y");
        assert_eq!(leads("http://a.com/", "https://a.com/").unwrap(), "https://a.com/");
        for bad in ["http://a.com/", "HTTP://a.com:443/", "file:///etc/passwd", "javascript:1", "https://u:p@a.com/", "http://"] {
            assert!(leads("https://a.com/", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rules_are_shown_as_they_are_written() {
        for rule in ["api.x.com", "*.x.com", "localhost:81", "[::1]:80", "127.0.0.1"] {
            assert_eq!(super::rule(rule).unwrap().to_string(), rule);
        }
        assert_eq!(super::rule("https://API.x.com/v1").unwrap().to_string(), "api.x.com:443");
    }

    /// Nobody has a name below `.invalid`, and to know that needs no network.
    #[test]
    fn a_name_that_does_not_exist_has_words_of_our_own() {
        use std::net::ToSocketAddrs;
        let e = || "no-such-name.invalid:80".to_socket_addrs().unwrap_err();
        assert!(no_name(&e()), "{:?}", e());
        assert_eq!(why(ureq::Error::Io(e())), "there is no computer with this name, or it cannot be found");
        assert!(is_of_proxy(&ureq::Error::Io(e())));
        assert_eq!(why(ureq::Error::HostNotFound), why(ureq::Error::Io(e())));
        let reset = || std::io::Error::from(std::io::ErrorKind::ConnectionReset);
        assert!(!no_name(&reset()) && why(ureq::Error::Io(reset())) == "the other side has closed the connection");
        assert!(!why(ureq::Error::Io(std::io::Error::from_raw_os_error(9_999))).contains("os error"));
    }

    #[test]
    fn reads_only_text() {
        assert_eq!(text("ñ".into(), "").unwrap(), "ñ");
        assert_eq!(text(vec![b'a', 0xf1], "text/html; charset=ISO-8859-1").unwrap(), "añ");
        assert!(text(vec![0xff, 0xf1], "image/png").is_none());
    }
}
