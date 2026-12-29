//! Requests of HTTP/1.1 as a server reads them: bytes come in as they arrive, and a request, a wish for more, or a refusal comes out.
//!
//! The rules are those of RFC 9110 (what HTTP means) and RFC 9112 (how HTTP/1.1 is written). Where being lax lets two programs
//! disagree about where a request ends, this parser refuses: that disagreement is how a request is smuggled past a proxy.
use crate::form::{parse_form, percent_decode};
use std::fmt;
use std::sync::Arc;

/// The most bytes of a request line, without its line end. A longer one is refused with 414.
pub const MAX_REQUEST_LINE: usize = 8 * 1024;
/// The most bytes of all header lines of one request, with their line ends. More is refused with 431. Trailers count too.
pub const MAX_HEADER_BYTES: usize = 32 * 1024;
/// The most header lines of one request. More is refused with 431. Trailers count too.
pub const MAX_HEADERS: usize = 100;
/// The most bytes of a body. More is refused with 413.
pub const MAX_BODY: usize = 1024 * 1024;
/// The most bytes of the line that gives the size of a chunk, with its extensions. This one is fixed.
pub const MAX_CHUNK_LINE: usize = 256;

/// The limits of one request. `Limits::default()` has the constants above. A caller may lower or raise each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of the request line, without its line end. More is 414.
    pub request_line: usize,
    /// Bytes of all header lines and trailers, with their line ends. More is 431.
    pub header_bytes: usize,
    /// Number of header lines and trailers. More is 431.
    pub headers: usize,
    /// Bytes of the body, after the chunks are taken apart. More is 413.
    pub body: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { request_line: MAX_REQUEST_LINE, header_bytes: MAX_HEADER_BYTES, headers: MAX_HEADERS, body: MAX_BODY }
    }
}

/// The methods that this crate knows (RFC 9110, 9.3, and PATCH of RFC 5789). Any other is refused with 501.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Method {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
    Options,
}

impl Method {
    /// All of them, in the order in which `Allow` names them.
    pub const ALL: [Method; 7] = [Method::Get, Method::Head, Method::Post, Method::Put, Method::Patch, Method::Delete, Method::Options];

    /// The name as it is written in a request: capital letters.
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
            Method::Options => "OPTIONS",
        }
    }

    /// The method with exactly this name. Names are case-sensitive (RFC 9110, 9.1).
    pub fn from_name(name: &str) -> Option<Method> {
        Method::ALL.into_iter().find(|m| m.as_str() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    Http10,
    Http11,
}

/// Header lines in the order in which they came. A name is found without regard to case.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Headers {
    list: Vec<(String, String)>,
}

impl Headers {
    pub fn new() -> Headers {
        Headers::default()
    }

    /// Header lines that a program made and that are only read again here. Nothing is checked.
    pub fn of(list: Vec<(String, String)>) -> Headers {
        Headers { list }
    }

    pub(crate) fn push(&mut self, name: String, value: String) {
        self.list.push((name, value));
    }

    /// The value of the first line with this name.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.list.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The values of all lines with this name, in their order.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.list.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// Every line as it came: name and value.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.list.iter().map(|(n, v)| (n.as_str(), v.as_str()))
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Whether the lists of all lines with this name, split at commas, have this word. Case does not count.
    pub fn has_token(&self, name: &str, token: &str) -> bool {
        self.all(name).any(|value| value.split(',').any(|part| part.trim_matches([' ', '\t']).eq_ignore_ascii_case(token)))
    }
}

/// One complete request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    /// The target exactly as it was written, with its query and its escapes.
    pub target: String,
    /// The path, percent-decoded, with `.` and `..` resolved. It begins with `/`, or is `*` for `OPTIONS *`.
    pub path: String,
    /// The pairs of the query, decoded, in their order.
    pub query: Vec<(String, String)>,
    pub version: Version,
    pub headers: Headers,
    pub body: Vec<u8>,
    /// The host of a target in the absolute form, `http://host/path`.
    authority: Option<String>,
}

impl Request {
    /// The host that the request is for: that of an absolute target, else the header `Host` (RFC 9112, 3.2.2).
    pub fn host(&self) -> Option<&str> {
        self.authority.as_deref().or_else(|| self.headers.get("host"))
    }

    /// The first value of the query with this name.
    pub fn query_value(&self, name: &str) -> Option<&str> {
        self.query.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// Whether the client lets the connection stay open after the answer (RFC 9112, 9.3).
    pub fn keep_alive(&self) -> bool {
        match self.version {
            Version::Http11 => !self.headers.has_token("connection", "close"),
            Version::Http10 => self.headers.has_token("connection", "keep-alive") && !self.headers.has_token("connection", "close"),
        }
    }
}

/// A request that is refused: the status to answer with, and one line for the user. The connection has to be closed after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    pub reason: String,
    /// Headers that the answer has to carry, as `Sec-WebSocket-Version` with 426.
    pub headers: Vec<(String, String)>,
}

impl Refusal {
    pub fn new(status: u16, reason: impl Into<String>) -> Refusal {
        Refusal { status, reason: reason.into(), headers: Vec::new() }
    }
}

fn bad(reason: impl Into<String>) -> Refusal {
    Refusal::new(400, reason)
}

/// What the parser says after it was fed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// All bytes were taken, and the request is not complete: read more.
    More,
    /// All bytes were taken. The head is complete and has `Expect: 100-continue`, and the body is not complete: send
    /// `response::CONTINUE` now and go on, or answer without the body and close the connection, because the parser
    /// still waits for that body. It is said once for each request.
    Expects,
    /// A complete request, and how many of the bytes of this call belong to it. The rest is the start of the next request.
    Done { request: Request, used: usize },
}

/// The request line, when it is read.
#[derive(Debug)]
struct Start {
    method: Method,
    target: String,
    path: String,
    query: Vec<(String, String)>,
    version: Version,
    authority: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// The request line and the headers.
    Head,
    /// So many bytes of a body with a length are missing.
    Body(usize),
    /// The line with the size of the next chunk.
    ChunkSize,
    /// So many bytes of this chunk are missing.
    ChunkData(usize),
    /// The line end after the bytes of a chunk.
    ChunkEnd,
    /// The trailers after the last chunk, up to the empty line.
    Trailers,
    /// A refusal was given. Nothing is read anymore.
    Broken,
}

/// Which line is read, for its limit and its refusal.
#[derive(Clone, Copy)]
enum Line {
    Request,
    Header,
    ChunkSize,
    ChunkEnd,
}

/// The most bytes of the body for a method and a path, in the place of `Limits::body`. It is asked when the head is complete, so nothing of
/// a body that is too long is kept, or even waited for.
#[derive(Clone)]
pub struct BodyLimit(pub Arc<LimitOf>);

type LimitOf = dyn Fn(Method, &str) -> usize + Send + Sync;

impl fmt::Debug for BodyLimit {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("BodyLimit")
    }
}

/// Reads the requests of one connection, one after the other.
///
/// It keeps what it has read of a request that is not complete: never more than the limits allow. After `Step::Done` it is
/// ready for the next request. After a refusal it refuses everything: the connection is to be closed.
#[derive(Debug)]
pub struct Parser {
    limits: Limits,
    body_limit: Option<BodyLimit>,
    state: State,
    /// The line that is being read, as far as it came.
    line: Vec<u8>,
    start: Option<Start>,
    headers: Headers,
    /// Bytes and number of the header lines and trailers so far.
    header_bytes: usize,
    header_count: usize,
    body: Vec<u8>,
    /// The request waits for `100 Continue`, and nobody was told yet.
    expects: bool,
}

/// Reads one request from the start of `bytes`, with a new parser. For a caller that keeps all bytes of a connection itself.
pub fn parse(bytes: &[u8], limits: &Limits) -> Result<Step, Refusal> {
    Parser::new(*limits).feed(bytes)
}

impl Parser {
    pub fn new(limits: Limits) -> Parser {
        Parser {
            limits,
            body_limit: None,
            state: State::Head,
            line: Vec::new(),
            start: None,
            headers: Headers::new(),
            header_bytes: 0,
            header_count: 0,
            body: Vec::new(),
            expects: false,
        }
    }

    /// The same, with a limit for the body that depends on the method and the path.
    pub fn with_body_limit(limits: Limits, body: BodyLimit) -> Parser {
        Parser { body_limit: Some(body), ..Parser::new(limits) }
    }

    /// Whether no byte of a request is held. When the client closes the connection now, nothing is lost.
    pub fn is_idle(&self) -> bool {
        self.state == State::Head && self.start.is_none() && self.line.is_empty()
    }

    /// How many bytes of the connection are kept at this moment, for the test that memory stays under the limits.
    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.line.len() + self.body.len() + self.headers.iter().map(|(name, value)| name.len() + value.len()).sum::<usize>()
    }

    /// Takes the next bytes of the connection.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Step, Refusal> {
        let step = self.run(bytes);
        if step.is_err() {
            self.state = State::Broken;
            self.line = Vec::new();
            self.body = Vec::new();
            self.headers = Headers::new();
        }
        step
    }

    fn run(&mut self, bytes: &[u8]) -> Result<Step, Refusal> {
        let mut at = 0;
        loop {
            match self.state {
                State::Broken => return Err(bad("a request on this connection was refused before: close it")),
                State::Head => {
                    let which = if self.start.is_none() { Line::Request } else { Line::Header };
                    let Some(line) = self.take_line(bytes, &mut at, which)? else { return Ok(Step::More) };
                    if self.start.is_none() {
                        // RFC 9112, 2.2: a server passes over empty lines before the request line
                        if !line.is_empty() {
                            self.start = Some(request_line(&line)?);
                        }
                    } else if line.is_empty() {
                        if let (Some(BodyLimit(limit)), Some(start)) = (&self.body_limit, &self.start) {
                            self.limits.body = limit(start.method, &start.path);
                        }
                        self.state = self.framing()?;
                        if self.state == State::Body(0) {
                            return Ok(self.done(at));
                        }
                    } else {
                        self.count_header(line.len())?;
                        let (name, value) = header_line(&line)?;
                        self.headers.push(name, value);
                    }
                }
                State::Body(missing) => {
                    let take = missing.min(bytes.len() - at);
                    self.body.extend_from_slice(&bytes[at..at + take]);
                    at += take;
                    if take == missing {
                        return Ok(self.done(at));
                    }
                    self.state = State::Body(missing - take);
                    return Ok(self.more());
                }
                State::ChunkSize => {
                    let Some(line) = self.take_line(bytes, &mut at, Line::ChunkSize)? else { return Ok(self.more()) };
                    let size = chunk_size(&line)?;
                    if size > (self.limits.body - self.body.len()) as u64 {
                        return Err(self.too_long_body());
                    }
                    self.state = if size == 0 { State::Trailers } else { State::ChunkData(size as usize) };
                }
                State::ChunkData(missing) => {
                    let take = missing.min(bytes.len() - at);
                    self.body.extend_from_slice(&bytes[at..at + take]);
                    at += take;
                    if take < missing {
                        self.state = State::ChunkData(missing - take);
                        return Ok(self.more());
                    }
                    self.state = State::ChunkEnd;
                }
                State::ChunkEnd => {
                    if self.take_line(bytes, &mut at, Line::ChunkEnd)?.is_none() {
                        return Ok(self.more());
                    }
                    self.state = State::ChunkSize;
                }
                State::Trailers => {
                    let Some(line) = self.take_line(bytes, &mut at, Line::Header)? else { return Ok(self.more()) };
                    if line.is_empty() {
                        return Ok(self.done(at));
                    }
                    // RFC 9112, 7.1.2: trailers may be dropped. They are checked as header lines first.
                    self.count_header(line.len())?;
                    header_line(&line)?;
                }
            }
        }
    }

    /// The bytes ran out after the head: this is the moment to tell about `Expect`.
    fn more(&mut self) -> Step {
        if std::mem::take(&mut self.expects) {
            Step::Expects
        } else {
            Step::More
        }
    }

    fn done(&mut self, used: usize) -> Step {
        let start = self.start.take().expect("a request is complete only after its first line");
        let request = Request {
            method: start.method,
            target: start.target,
            path: start.path,
            query: start.query,
            version: start.version,
            headers: std::mem::take(&mut self.headers),
            body: std::mem::take(&mut self.body),
            authority: start.authority,
        };
        *self = Parser { body_limit: self.body_limit.take(), ..Parser::new(self.limits) };
        Step::Done { request, used }
    }

    fn too_long_body(&self) -> Refusal {
        Refusal::new(413, format!("the body is longer than the limit of {} bytes", self.limits.body))
    }

    /// The most bytes that this line may have without its line end, and the refusal for a longer one.
    fn line_limit(&self, which: Line) -> (usize, Refusal) {
        match which {
            Line::Request => {
                let limit = self.limits.request_line;
                (limit, Refusal::new(414, format!("the request line is longer than the limit of {limit} bytes")))
            }
            Line::Header => {
                let limit = self.limits.header_bytes;
                let refusal = Refusal::new(431, format!("the headers are longer than the limit of {limit} bytes"));
                (limit.saturating_sub(self.header_bytes).saturating_sub(2), refusal)
            }
            Line::ChunkSize => (MAX_CHUNK_LINE, bad(format!("the line with the size of a chunk is longer than {MAX_CHUNK_LINE} bytes"))),
            // RFC 9112, 7.1: after the bytes of a chunk comes its line end, and nothing else
            Line::ChunkEnd => (0, bad("a chunk has more bytes than its size says")),
        }
    }

    /// The next line without its line end, or `None` when its end did not come yet. Never keeps more than the limit of the line.
    ///
    /// RFC 9112, 2.2: a line ends with CR LF. A lone LF and a lone CR are refused, because programs disagree about them.
    fn take_line(&mut self, bytes: &[u8], at: &mut usize, which: Line) -> Result<Option<Vec<u8>>, Refusal> {
        let (limit, over) = self.line_limit(which);
        let rest = &bytes[*at..];
        let room = limit.saturating_add(2).saturating_sub(self.line.len());
        let window = &rest[..rest.len().min(room)];
        let Some(end) = window.iter().position(|&b| b == b'\n') else {
            if window.len() == room {
                // So many bytes without an end: even when the end comes next, the line is too long
                return Err(over);
            }
            self.line.extend_from_slice(window);
            *at += window.len();
            return Ok(None);
        };
        self.line.extend_from_slice(&window[..=end]);
        *at += end + 1;
        let mut line = std::mem::take(&mut self.line);
        line.pop();
        if line.pop() != Some(b'\r') {
            return Err(bad("a line ends with LF alone, and not with CR LF"));
        }
        if line.contains(&b'\r') {
            return Err(bad("a line has a CR that no LF follows"));
        }
        // The window had room for the limit and the line end, so the line is not longer than the limit
        Ok(Some(line))
    }

    /// Counts one header line or trailer of this length against the limits.
    fn count_header(&mut self, length: usize) -> Result<(), Refusal> {
        self.header_count += 1;
        self.header_bytes += length + 2;
        if self.header_count > self.limits.headers {
            return Err(Refusal::new(431, format!("there are more than the limit of {} headers", self.limits.headers)));
        }
        // The bytes were checked when the line was taken
        Ok(())
    }

    /// The head is complete: decides how long the body is. This is where smuggling is stopped.
    fn framing(&mut self) -> Result<State, Refusal> {
        let version = self.start.as_ref().map(|s| s.version);
        // RFC 9112, 3.2: exactly one Host in HTTP/1.1, and never two
        let hosts: Vec<&str> = self.headers.all("host").collect();
        match hosts.as_slice() {
            [] if version == Some(Version::Http11) => return Err(bad("a request of HTTP/1.1 needs the header Host")),
            [] => {}
            [host] => {
                if host.bytes().any(|b| !b.is_ascii_graphic() || matches!(b, b'/' | b'?' | b'#' | b'@' | b'\\')) {
                    return Err(bad("the header Host is not a host and a port"));
                }
            }
            _ => return Err(bad("there is more than one header Host")),
        }
        let codings: Vec<&str> =
            self.headers.all("transfer-encoding").flat_map(|v| v.split(',')).map(|c| c.trim_matches([' ', '\t'])).collect();
        let lengths: Vec<&str> =
            self.headers.all("content-length").flat_map(|v| v.split(',')).map(|c| c.trim_matches([' ', '\t'])).collect();
        if !codings.is_empty() {
            // RFC 9112, 6.1: HTTP/1.0 has no transfer codings, and such a message is faulty
            if version == Some(Version::Http10) {
                return Err(bad("a request of HTTP/1.0 has Transfer-Encoding"));
            }
            // RFC 9112, 6.3, rule 3: both together is how a request is smuggled
            if !lengths.is_empty() {
                return Err(bad("the request has both Content-Length and Transfer-Encoding"));
            }
            let chunked = |coding: &&str| coding.eq_ignore_ascii_case("chunked");
            let (last, before) = codings.split_last().expect("the list is not empty");
            // RFC 9112, 6.3, rule 4: chunked has to be the last coding. 6.1: and it is applied once.
            if !chunked(last) {
                return Err(bad("the last Transfer-Encoding is not chunked, so the body has no end"));
            }
            if before.iter().any(chunked) {
                return Err(bad("Transfer-Encoding names chunked more than once"));
            }
            // RFC 9112, 6.1: a coding that is not understood is answered with 501
            if let Some(other) = before.first() {
                return Err(Refusal::new(501, format!("the Transfer-Encoding {other:?} is not known here: only chunked is")));
            }
            self.expects = self.expects_continue();
            return Ok(State::ChunkSize);
        }
        // RFC 9112, 6.3, rule 7: without a length there is no body
        let Some(first) = lengths.first() else { return Ok(State::Body(0)) };
        // RFC 9110, 8.6: a length is digits and nothing else. RFC 9112, 6.3, rule 5: several are fine only when they are the same.
        let number = |text: &str| -> Result<Option<u64>, Refusal> {
            if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad(format!("the Content-Length {text:?} is not a number of digits only")));
            }
            Ok(text.parse::<u64>().ok())
        };
        let length = number(first)?;
        for other in &lengths[1..] {
            if number(other)? != length || length.is_none() {
                return Err(bad("the request has several Content-Length that differ"));
            }
        }
        match length {
            Some(length) if length <= self.limits.body as u64 => {
                self.expects = length > 0 && self.expects_continue();
                Ok(State::Body(length as usize))
            }
            _ => Err(self.too_long_body()),
        }
    }

    /// RFC 9110, 10.1.1: the expectation of a request of HTTP/1.1. In HTTP/1.0 it is ignored.
    fn expects_continue(&self) -> bool {
        self.start.as_ref().is_some_and(|s| s.version == Version::Http11) && self.headers.has_token("expect", "100-continue")
    }
}

/// RFC 9110, 5.6.2: the bytes of a token, which names of methods and of headers are made of.
pub(crate) fn is_token(text: &[u8]) -> bool {
    !text.is_empty() && text.iter().all(|&b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// RFC 9112, 3: `method SP request-target SP HTTP-version`, with one space each.
fn request_line(line: &[u8]) -> Result<Start, Refusal> {
    let parts: Vec<&[u8]> = line.split(|&b| b == b' ').collect();
    let [method, target, version] = parts.as_slice() else {
        return Err(bad("the request line is not a method, a target and a version with one space between them"));
    };
    // RFC 9112, 2.3: the version is HTTP, a slash, a digit, a dot and a digit, in capital letters
    let version = match *version {
        b"HTTP/1.1" => Version::Http11,
        b"HTTP/1.0" => Version::Http10,
        [b'H', b'T', b'T', b'P', b'/', major, b'.', minor] if major.is_ascii_digit() && minor.is_ascii_digit() => {
            return Err(Refusal::new(505, "this server speaks HTTP/1.0 and HTTP/1.1 only"));
        }
        _ => return Err(bad("the request line does not end with a version such as HTTP/1.1")),
    };
    if !is_token(method) {
        return Err(bad("the method is not a word"));
    }
    let name = std::str::from_utf8(method).expect("a token is ASCII");
    // RFC 9110, 15.6.2: a method that the server does not know is 501
    let Some(method) = Method::from_name(name) else {
        return Err(Refusal::new(501, format!("the method {name} is not known here")));
    };
    // RFC 3986, 3: an address is visible ASCII. Everything else is written with %.
    if target.is_empty() || !target.iter().all(u8::is_ascii_graphic) {
        return Err(bad("the target has bytes that are not visible ASCII"));
    }
    let target = std::str::from_utf8(target).expect("it is ASCII").to_string();
    let (path, query, authority) = split_target(method, &target)?;
    Ok(Start { method, target, path, query, version, authority })
}

/// RFC 9112, 3.2: the forms of a target. Gives the decoded path, the query, and the host of the absolute form.
#[allow(clippy::type_complexity)]
fn split_target(method: Method, target: &str) -> Result<(String, Vec<(String, String)>, Option<String>), Refusal> {
    // 3.2.4: the asterisk form, for OPTIONS only
    if target == "*" {
        return if method == Method::Options {
            Ok(("*".to_string(), Vec::new(), None))
        } else {
            Err(bad("the target * is for OPTIONS only"))
        };
    }
    let lower = target.get(..8).unwrap_or(target).to_ascii_lowercase();
    let scheme = if lower.starts_with("http://") {
        7
    } else if lower.starts_with("https://") {
        8
    } else {
        0
    };
    // 3.2.1: the origin form begins with a slash. 3.2.2: the absolute form has the host before it.
    let (authority, rest) = if scheme > 0 {
        let after = &target[scheme..];
        let end = after.find(['/', '?']).unwrap_or(after.len());
        if end == 0 || after[..end].contains('@') {
            return Err(bad("the target has no host, or a user before it"));
        }
        (Some(after[..end].to_string()), &after[end..])
    } else if target.starts_with('/') {
        (None, target)
    } else {
        return Err(bad("the target does not begin with / or with http://"));
    };
    if rest.contains('#') {
        return Err(bad("the target has a # in it"));
    }
    let (raw_path, raw_query) = rest.split_once('?').unwrap_or((rest, ""));
    let decoded = percent_decode(raw_path.as_bytes(), false).map_err(|e| bad(format!("the path cannot be decoded: {e}")))?;
    if decoded.contains(&0) {
        return Err(bad("the path has a NUL byte"));
    }
    let decoded = String::from_utf8(decoded).map_err(|_| bad("the path is not UTF-8 after decoding"))?;
    let path = resolve_dots(&decoded)?;
    let query = parse_form(raw_query.as_bytes()).map_err(|e| bad(format!("the query cannot be decoded: {e}")))?;
    Ok((path, query, authority))
}

/// Takes `.` and `..` out of a decoded path (RFC 3986, 5.2.4), and refuses a path that would go above the root.
///
/// This is done after decoding, so `%2e%2e` and `..%2f` do not get through. A `..` between backslashes is refused too:
/// on Windows a backslash parts folders.
fn resolve_dots(path: &str) -> Result<String, Refusal> {
    let mut kept: Vec<&str> = Vec::new();
    let mut folder = false;
    for segment in path.strip_prefix('/').unwrap_or(path).split('/') {
        folder = matches!(segment, "." | "..");
        match segment {
            "." => {}
            ".." => {
                if kept.pop().is_none() {
                    return Err(bad("the path leaves the root through .."));
                }
            }
            _ if segment.split('\\').any(|piece| piece == "..") => return Err(bad("the path has .. beside a backslash")),
            _ => kept.push(segment),
        }
    }
    let mut out = format!("/{}", kept.join("/"));
    if folder && !kept.is_empty() {
        out.push('/');
    }
    Ok(out)
}

/// RFC 9112, 5: `name ":" OWS value OWS`. Gives the name as written and the value without the space around it.
pub(crate) fn header_line(line: &[u8]) -> Result<(String, String), Refusal> {
    // 5.2: a line that begins with a space continues the line before. That is refused.
    if matches!(line.first(), Some(b' ' | b'\t')) {
        return Err(bad("a header line begins with a space: folded lines are not accepted"));
    }
    let Some(colon) = line.iter().position(|&b| b == b':') else { return Err(bad("a header line has no colon")) };
    let name = &line[..colon];
    // 5.1: no space between the name and the colon, because programs disagree about what the name is then
    if matches!(name.last(), Some(b' ' | b'\t')) {
        return Err(bad("a header has a space before its colon"));
    }
    if !is_token(name) {
        return Err(bad("the name of a header is empty or has a sign that a name may not have"));
    }
    let mut value = &line[colon + 1..];
    while let [b' ' | b'\t', rest @ ..] = value {
        value = rest;
    }
    while let [rest @ .., b' ' | b'\t'] = value {
        value = rest;
    }
    let name = std::str::from_utf8(name).expect("a token is ASCII").to_string();
    // RFC 9110, 5.5: no control characters in a value, apart from a tab
    if value.iter().any(|&b| (b < 0x20 && b != b'\t') || b == 0x7f) {
        return Err(bad(format!("the value of the header {name} has a control character")));
    }
    let Ok(value) = std::str::from_utf8(value) else { return Err(bad(format!("the value of the header {name} is not UTF-8"))) };
    Ok((name, value.to_string()))
}

/// RFC 9112, 7.1: the size of a chunk is hexadecimal digits. Extensions after a `;` are checked for control characters and ignored.
fn chunk_size(line: &[u8]) -> Result<u64, Refusal> {
    let digits = line.iter().take_while(|b| b.is_ascii_hexdigit()).count();
    // 16 digits are all that 64 bits hold. No sign, no 0x and no space: programs disagree about those.
    if digits == 0 || digits > 16 {
        return Err(bad("the size of a chunk is not 1 to 16 hexadecimal digits"));
    }
    let extension = &line[digits..];
    if !extension.is_empty() && (extension[0] != b';' || extension.iter().any(|&b| (b < 0x20 && b != b'\t') || b >= 0x7f)) {
        return Err(bad("after the size of a chunk comes something that is not an extension"));
    }
    let text = std::str::from_utf8(&line[..digits]).expect("digits are ASCII");
    Ok(u64::from_str_radix(text, 16).expect("16 hexadecimal digits fit"))
}
