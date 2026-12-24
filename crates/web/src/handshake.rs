//! The opening handshake of WebSocket (RFC 6455, 4): a server checks the request and answers it, and a client writes the
//! request and checks the answer. No extension is offered or accepted, so there is no compression.
//!
//! The header `Origin` is not looked at. A server that is only for the pages of some sites reads it from the request and
//! refuses the others itself, before it calls `accept` (RFC 6455, 10.2): a browser sends it, and other clients may lie.
use crate::hash::{base64_decode, base64_encode, sha1};
use crate::request::{header_line, is_token, Headers, Method, Refusal, Request, Version, MAX_HEADERS, MAX_HEADER_BYTES};
use crate::response::Response;
use std::fmt;

/// RFC 6455, 1.3: the text that every server adds to the key before it hashes it.
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// The value of `Sec-WebSocket-Accept` for a `Sec-WebSocket-Key` (RFC 6455, 4.2.2, step 5.4).
pub fn accept_key(key: &str) -> String {
    base64_encode(&sha1(format!("{key}{GUID}").as_bytes()))
}

/// Whether the request asks to become a WebSocket: its `Upgrade` names `websocket`. `accept` checks everything else.
pub fn is_upgrade(request: &Request) -> bool {
    request.headers.has_token("upgrade", "websocket")
}

/// The subprotocols that the client offers in `Sec-WebSocket-Protocol`, in its order.
pub fn offered_protocols(request: &Request) -> Vec<String> {
    let parts = request.headers.all("sec-websocket-protocol").flat_map(|v| v.split(','));
    parts.map(|p| p.trim_matches([' ', '\t']).to_string()).filter(|p| !p.is_empty()).collect()
}

/// Checks the opening of a client (RFC 6455, 4.2.1) and gives the answer 101 that opens the WebSocket (4.2.2).
///
/// `protocol` is the subprotocol that the server chose from `offered_protocols`, if any. A refusal has status 400, or 426
/// with the version that is spoken here when the client asked for another (4.4).
pub fn accept(request: &Request, protocol: Option<&str>) -> Result<Response, Refusal> {
    let bad = |reason: &str| Err(Refusal::new(400, format!("not an opening of a WebSocket: {reason}")));
    if request.method != Method::Get || request.version != Version::Http11 {
        return bad("it has to be a GET of HTTP/1.1");
    }
    if !is_upgrade(request) {
        return bad("the header Upgrade does not name websocket");
    }
    if !request.headers.has_token("connection", "upgrade") {
        return bad("the header Connection does not name Upgrade");
    }
    let keys: Vec<&str> = request.headers.all("sec-websocket-key").collect();
    let [key] = keys.as_slice() else { return bad("there has to be exactly one Sec-WebSocket-Key") };
    if base64_decode(key).is_none_or(|bytes| bytes.len() != 16) {
        return bad("the Sec-WebSocket-Key is not 16 bytes in base64");
    }
    let versions: Vec<&str> = request.headers.all("sec-websocket-version").collect();
    if versions != ["13"] {
        let mut refusal = Refusal::new(426, "this server speaks version 13 of WebSocket only");
        refusal.headers = vec![("Upgrade".to_string(), "websocket".to_string()), ("Sec-WebSocket-Version".to_string(), "13".to_string())];
        return Err(refusal);
    }
    let mut answer = Response::new(101);
    let mut put = |name: &str, value: &str| answer.set(name, value).map_err(|e| Refusal::new(400, e.to_string()));
    put("Upgrade", "websocket")?;
    put("Connection", "Upgrade")?;
    put("Sec-WebSocket-Accept", &accept_key(key))?;
    if let Some(protocol) = protocol {
        // RFC 6455, 4.2.2, step 5.5: only one that the client offered
        if !offered_protocols(request).iter().any(|offered| offered == protocol) {
            return bad("the client did not offer the subprotocol that was chosen");
        }
        put("Sec-WebSocket-Protocol", protocol)?;
    }
    Ok(answer)
}

/// Why the handshake of a client failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandshakeError {
    /// The host, the target or a subprotocol that the caller gave cannot be written into a request.
    Input(String),
    /// The answer has more bytes than a head may have, and no end.
    TooLong,
    /// The answer is not an answer of HTTP/1.1.
    Malformed(String),
    /// The server answered with this status and not with 101.
    Status(u16),
    /// `Upgrade: websocket` or `Connection: Upgrade` is missing in the answer.
    NotUpgraded,
    /// `Sec-WebSocket-Accept` is missing or is not the one for the key.
    Accept,
    /// The server chose a subprotocol that was not offered.
    Protocol,
    /// The server names an extension, and none was offered.
    Extension,
}

impl fmt::Display for HandshakeError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            HandshakeError::Input(why) => write!(f, "the opening of the WebSocket cannot be written: {why}"),
            HandshakeError::TooLong => write!(f, "the answer of the server has no end after {} bytes", MAX_HEADER_BYTES),
            HandshakeError::Malformed(why) => write!(f, "the answer of the server is not HTTP/1.1: {why}"),
            HandshakeError::Status(status) => write!(f, "the server answered {status} and did not open a WebSocket"),
            HandshakeError::NotUpgraded => write!(f, "the answer of the server lacks Upgrade: websocket or Connection: Upgrade"),
            HandshakeError::Accept => write!(f, "the Sec-WebSocket-Accept of the server is not the one for the key that was sent"),
            HandshakeError::Protocol => write!(f, "the server chose a subprotocol that was not offered"),
            HandshakeError::Extension => write!(f, "the server names an extension, and none was offered"),
        }
    }
}

/// The opening that a client sends (RFC 6455, 4.1). The 16 bytes of the key have to be random and new for each connection:
/// the caller gives them, because this crate has no source of randomness.
pub fn client_request(host: &str, target: &str, key: [u8; 16], protocols: &[&str]) -> Result<Vec<u8>, HandshakeError> {
    let input = |why: &str| Err(HandshakeError::Input(why.to_string()));
    if host.is_empty() || host.bytes().any(|b| !b.is_ascii_graphic() || matches!(b, b'/' | b'?' | b'#' | b'@' | b'\\')) {
        return input("the host is not a name and a port");
    }
    if !target.starts_with('/') || target.bytes().any(|b| !b.is_ascii_graphic() || b == b'#') {
        return input("the target has to begin with / and be visible ASCII without #");
    }
    for (at, protocol) in protocols.iter().enumerate() {
        if !is_token(protocol.as_bytes()) || protocols[..at].contains(protocol) {
            return input("a subprotocol is a word, and is named once");
        }
    }
    let mut out = format!("GET {target} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n");
    out.push_str(&format!("Sec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n", base64_encode(&key)));
    if !protocols.is_empty() {
        out.push_str(&format!("Sec-WebSocket-Protocol: {}\r\n", protocols.join(", ")));
    }
    out.push_str("\r\n");
    Ok(out.into_bytes())
}

/// The handshake is done: so many bytes were the answer, and the rest are frames. `protocol` is what the server chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub used: usize,
    pub protocol: Option<String>,
}

/// Checks the answer of a server to `client_request` with the same key and subprotocols (RFC 6455, 4.1).
///
/// `bytes` is everything that came so far. `Ok(None)` means that the answer is not complete: read more and call again.
pub fn client_check(bytes: &[u8], key: [u8; 16], protocols: &[&str]) -> Result<Option<Accepted>, HandshakeError> {
    let Some(end) = bytes.windows(4).take(MAX_HEADER_BYTES).position(|w| w == b"\r\n\r\n") else {
        return if bytes.len() > MAX_HEADER_BYTES { Err(HandshakeError::TooLong) } else { Ok(None) };
    };
    let malformed = |why: &str| HandshakeError::Malformed(why.to_string());
    let Ok(head) = std::str::from_utf8(&bytes[..end]) else { return Err(malformed("it is not UTF-8")) };
    let mut lines = head.split("\r\n");
    // RFC 9112, 4: HTTP-version SP status-code SP [ reason-phrase ]
    let status_line = lines.next().unwrap_or("");
    let status = status_line.strip_prefix("HTTP/1.1 ").and_then(|rest| rest.split_once(' ')).map(|(code, _)| code);
    let Some(status) = status.filter(|code| code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit())) else {
        return Err(malformed("the first line is not HTTP/1.1, a status of three digits and its words"));
    };
    if status_line.bytes().any(|b| b < 0x20 && b != b'\t') {
        return Err(malformed("the first line has a control character"));
    }
    let mut headers = Headers::new();
    for line in lines {
        if headers.len() == MAX_HEADERS {
            return Err(malformed("there are too many headers"));
        }
        let (name, value) = header_line(line.as_bytes()).map_err(|refusal| HandshakeError::Malformed(refusal.reason))?;
        headers.push(name, value);
    }
    let status: u16 = status.parse().expect("three digits fit");
    if status != 101 {
        return Err(HandshakeError::Status(status));
    }
    if !headers.has_token("upgrade", "websocket") || !headers.has_token("connection", "upgrade") {
        return Err(HandshakeError::NotUpgraded);
    }
    let accepts: Vec<&str> = headers.all("sec-websocket-accept").collect();
    if accepts != [accept_key(&base64_encode(&key)).as_str()] {
        return Err(HandshakeError::Accept);
    }
    if headers.get("sec-websocket-extensions").is_some() {
        return Err(HandshakeError::Extension);
    }
    let chosen: Vec<&str> = headers.all("sec-websocket-protocol").collect();
    let protocol = match chosen.as_slice() {
        [] => None,
        [one] if protocols.contains(one) => Some(one.to_string()),
        _ => return Err(HandshakeError::Protocol),
    };
    Ok(Some(Accepted { used: end + 4, protocol }))
}
