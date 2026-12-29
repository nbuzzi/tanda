//! Answers of HTTP/1.1 as a server writes them: status, headers and body become bytes, and the length is always right.
//!
//! The crate writes `Content-Length`, `Transfer-Encoding` and `Date` itself, so a caller cannot get them wrong.
//! Nothing with a CR, LF, NUL or another control character is ever written into a header: a line end there is how one
//! answer would be split into two.
use crate::request::{is_token, Method, Refusal, Request, Version};
use std::fmt;

/// The answer to `Step::Expects`: the client may send its body now (RFC 9110, 15.2.1).
pub const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";

/// Why an answer could not be written. Nothing was written then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteError {
    /// A status has three digits, from 100 to 999.
    Status(u16),
    /// The name of a header is empty or has a sign that a name may not have.
    HeaderName(String),
    /// The value of the header with this name has a CR, LF, NUL or another control character.
    HeaderValue(String),
    /// The crate writes this header itself.
    Reserved(String),
    /// An answer with this status has no body.
    Body(u16),
    /// A redirect has status 301, 302, 303, 307 or 308, and a place to go to.
    Redirect(u16),
    /// A stream writes its body in pieces, and this answer has a body already.
    StreamWithBody,
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            WriteError::Status(status) => write!(f, "the status {status} is not between 100 and 999"),
            WriteError::HeaderName(name) => write!(f, "{name:?} is not the name of a header"),
            WriteError::HeaderValue(name) => write!(f, "the value of the header {name} has a line end or another control character"),
            WriteError::Reserved(name) => write!(f, "the header {name} is written by the server itself"),
            WriteError::Body(status) => write!(f, "an answer with status {status} has no body"),
            WriteError::Redirect(status) => write!(f, "a redirect needs status 301, 302, 303, 307 or 308 and a place, and not {status}"),
            WriteError::StreamWithBody => write!(f, "an answer that is a stream cannot have a body too"),
        }
    }
}

/// What an answer has to know about the request, and the time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context {
    /// The request was HEAD: the body is not written.
    pub head: bool,
    /// The client lets the connection stay open.
    pub keep_alive: bool,
    /// The client speaks HTTP/1.0: it does not know `chunked`, and it has to be told that the connection stays.
    pub http10: bool,
    /// Seconds since 1970 in UTC, for the header `Date`. Without it no `Date` is written: this crate reads no clock.
    pub date: Option<u64>,
}

impl Context {
    pub fn of(request: &Request) -> Context {
        Context {
            head: request.method == Method::Head,
            keep_alive: request.keep_alive(),
            http10: request.version == Version::Http10,
            date: None,
        }
    }

    /// For an answer to a request that could not be read: the connection closes after it.
    pub fn closing() -> Context {
        Context { head: false, keep_alive: false, http10: false, date: None }
    }

    /// The same, with the time of now.
    pub fn at(mut self, seconds: u64) -> Context {
        self.date = Some(seconds);
        self
    }
}

/// The bytes to send, and whether the connection stays open after them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub bytes: Vec<u8>,
    pub keep_alive: bool,
}

/// One answer. Its headers are checked when they are put in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16) -> Response {
        Response { status, headers: Vec::new(), body: Vec::new() }
    }

    /// An answer with text in UTF-8.
    pub fn text(status: u16, text: &str) -> Response {
        Response { status, headers: vec![content_type("text/plain; charset=utf-8")], body: text.as_bytes().to_vec() }
    }

    /// An answer with JSON that the caller made. The bytes are not checked.
    pub fn json(status: u16, json: Vec<u8>) -> Response {
        Response { status, headers: vec![content_type("application/json")], body: json }
    }

    /// An answer that sends the client to another place (RFC 9110, 15.4).
    pub fn redirect(status: u16, location: &str) -> Result<Response, WriteError> {
        if !matches!(status, 301 | 302 | 303 | 307 | 308) || location.is_empty() {
            return Err(WriteError::Redirect(status));
        }
        Response::new(status).with("Location", location)
    }

    /// The same answer with one more header line. A name may be there several times, as `Set-Cookie` is.
    pub fn with(mut self, name: &str, value: &str) -> Result<Response, WriteError> {
        check_header(name, value)?;
        self.headers.push((name.to_string(), value.to_string()));
        Ok(self)
    }

    /// Puts a header in the place of all lines with this name.
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), WriteError> {
        check_header(name, value)?;
        self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        self.headers.push((name.to_string(), value.to_string()));
        Ok(())
    }

    /// Takes all lines with this name out, and gives the value of the first one.
    pub fn take(&mut self, name: &str) -> Option<String> {
        let value = self.header(name).map(String::from);
        self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        value
    }

    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    /// The value of the first header with this name, without regard to case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    fn says_close(&self) -> bool {
        let named = self.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("connection"));
        named.flat_map(|(_, v)| v.split(',')).any(|part| part.trim_matches([' ', '\t']).eq_ignore_ascii_case("close"))
    }

    /// The status line, the headers of the caller, and what follows from the connection. Gives whether the connection stays.
    fn head(&self, context: &Context, keep_alive: bool, out: &mut Vec<u8>) {
        out.extend_from_slice(format!("HTTP/1.1 {} {}\r\n", self.status, reason(self.status)).as_bytes());
        let mut line = |name: &str, value: &str| out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        for (name, value) in &self.headers {
            line(name, value);
        }
        if let Some(seconds) = context.date {
            line("Date", &http_date(seconds));
        }
        // RFC 9112, 9.6: who wants to close says so. 9.3: a client of HTTP/1.0 has to be told that the connection stays.
        if !keep_alive && !self.says_close() {
            line("Connection", "close");
        } else if keep_alive && context.http10 && self.header("connection").is_none() {
            line("Connection", "keep-alive");
        }
    }

    /// RFC 9110, 6.4.1: answers to which a body never belongs.
    fn bodiless(&self) -> bool {
        self.status < 200 || self.status == 204 || self.status == 304
    }

    fn check_status(&self) -> Result<(), WriteError> {
        if !(100..=999).contains(&self.status) {
            return Err(WriteError::Status(self.status));
        }
        Ok(())
    }

    /// The whole answer as bytes.
    ///
    /// The connection stays open when the client lets it and the answer has no `Connection: close`. After status 101 the
    /// connection stays, and speaks another protocol.
    pub fn to_bytes(&self, context: &Context) -> Result<Written, WriteError> {
        self.check_status()?;
        if self.bodiless() && !self.body.is_empty() {
            return Err(WriteError::Body(self.status));
        }
        let keep_alive = self.status == 101 || (context.keep_alive && !self.says_close());
        let mut bytes = Vec::with_capacity(self.body.len() + 256);
        self.head(context, keep_alive, &mut bytes);
        // RFC 9110, 8.6: no length with 1xx and 204. With 304 it would be that of the answer 200, which is not known here.
        if !self.bodiless() {
            bytes.extend_from_slice(format!("Content-Length: {}\r\n", self.body.len()).as_bytes());
        }
        bytes.extend_from_slice(b"\r\n");
        // RFC 9110, 9.3.2: the answer to HEAD has the headers of GET, and no body
        if !context.head {
            bytes.extend_from_slice(&self.body);
        }
        Ok(Written { bytes, keep_alive })
    }

    /// The head of an answer whose body comes in pieces, and what writes the pieces. For long answers of unknown length.
    ///
    /// A client of HTTP/1.1 gets `Transfer-Encoding: chunked` (RFC 9112, 7.1). A client of HTTP/1.0 does not know it:
    /// it gets the bytes as they are, and the end of the connection is the end of the body (RFC 9112, 6.3, rule 8).
    pub fn stream(&self, context: &Context) -> Result<(Written, Stream), WriteError> {
        self.check_status()?;
        if self.bodiless() {
            return Err(WriteError::Body(self.status));
        }
        if !self.body.is_empty() {
            return Err(WriteError::StreamWithBody);
        }
        let keep_alive = context.keep_alive && !self.says_close() && !context.http10;
        let mut bytes = Vec::with_capacity(256);
        self.head(context, keep_alive, &mut bytes);
        if !context.http10 {
            bytes.extend_from_slice(b"Transfer-Encoding: chunked\r\n");
        }
        bytes.extend_from_slice(b"\r\n");
        let kind = match (context.head, context.http10) {
            (true, _) => Kind::Silent,
            (false, true) => Kind::Raw,
            (false, false) => Kind::Chunked,
        };
        Ok((Written { bytes, keep_alive }, Stream { kind }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Chunked,
    /// For HTTP/1.0: the bytes as they are.
    Raw,
    /// For HEAD: nothing.
    Silent,
}

/// Writes the pieces of a body after `Response::stream` wrote the head.
#[derive(Debug, PartialEq, Eq)]
pub struct Stream {
    kind: Kind,
}

impl Stream {
    /// The bytes to send for this piece. An empty piece sends nothing, because an empty chunk would end the body.
    pub fn chunk(&self, data: &[u8]) -> Vec<u8> {
        match self.kind {
            Kind::Chunked if !data.is_empty() => {
                let mut out = format!("{:x}\r\n", data.len()).into_bytes();
                out.extend_from_slice(data);
                out.extend_from_slice(b"\r\n");
                out
            }
            Kind::Raw => data.to_vec(),
            _ => Vec::new(),
        }
    }

    /// The bytes that end the body. No trailers are written.
    pub fn end(self) -> Vec<u8> {
        match self.kind {
            Kind::Chunked => b"0\r\n\r\n".to_vec(),
            _ => Vec::new(),
        }
    }
}

impl Refusal {
    /// The answer for this refusal: its status, its line as text, and `Connection: close`.
    pub fn response(&self) -> Response {
        let mut answer = Response::text(self.status, &format!("{}\n", self.reason));
        answer.headers.push(("Connection".to_string(), "close".to_string()));
        // A refusal made by this crate has good headers. One that a caller filled with bad ones loses them.
        answer.headers.extend(self.headers.iter().filter(|(name, value)| check_header(name, value).is_ok()).cloned());
        answer
    }
}

fn content_type(value: &str) -> (String, String) {
    ("Content-Type".to_string(), value.to_string())
}

/// RFC 9110, 5.1 and 5.5: a name is a token, and a value has no CR, LF, NUL or other control character. A tab is fine.
fn check_header(name: &str, value: &str) -> Result<(), WriteError> {
    if !is_token(name.as_bytes()) {
        return Err(WriteError::HeaderName(name.to_string()));
    }
    if value.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
        return Err(WriteError::HeaderValue(name.to_string()));
    }
    if ["content-length", "transfer-encoding", "date"].iter().any(|own| name.eq_ignore_ascii_case(own)) {
        return Err(WriteError::Reserved(name.to_string()));
    }
    Ok(())
}

/// The standard words for a status (RFC 9110, 15, and RFC 6585 for 428 to 431). Empty for a status without standard words.
pub fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        101 => "Switching Protocols",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Content Too Large",
        414 => "URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        417 => "Expectation Failed",
        421 => "Misdirected Request",
        422 => "Unprocessable Content",
        426 => "Upgrade Required",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        _ => "",
    }
}

/// A time as HTTP writes it (RFC 9110, 5.6.7): `Sun, 06 Nov 1994 08:49:37 GMT`, from seconds since 1970 in UTC.
pub fn http_date(seconds: u64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = seconds / 86_400;
    let (hour, minute, second) = (seconds % 86_400 / 3600, seconds % 3600 / 60, seconds % 60);
    // Days to a date of the calendar, counted in years that begin in March, so that the day of a leap year is the last one
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    let weekday = DAYS[(days % 7) as usize];
    format!("{weekday}, {day:02} {} {year:04} {hour:02}:{minute:02}:{second:02} GMT", MONTHS[(month - 1) as usize])
}
