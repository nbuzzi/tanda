//! No bytes may break a parser, whatever they are: random bytes and damaged good messages never make a panic, a loop
//! without progress, or more kept memory than the limits allow. And the pieces in which bytes come never change the answer.
use crate::conn::{Connection, Event, NO_KEY};
use crate::cookie::parse_cookies;
use crate::form::{parse_form, percent_decode};
use crate::frame::{parse_frame, write_frame, Opcode, Role, MAX_CONTROL};
use crate::handshake::client_check;
use crate::hash::{base64_decode, base64_encode};
use crate::request::{is_token, Limits, Parser, Refusal, Request, Step, MAX_CHUNK_LINE};
use crate::route::{Found, Routes};

/// A small generator with a fixed seed (xorshift64*), so that a failure comes again.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }

    /// A number below `n`, which is not 0.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() >> 33) as usize % n
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }

    pub fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
}

/// Bytes that mean something to a parser, so that damage with them goes deeper than noise.
const SHARP: &[u8] = b"\r\n \t:;,=%./\\?#*{}\"0123456789abcdefABCDEFGHTP-\x00\x7f\x80\xff";

/// Changes a good message in one to three places: a bit, a byte, something put in, cut out, doubled, or the end cut off.
fn damage(good: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut bytes = good.to_vec();
    for _ in 0..=rng.below(3) {
        if bytes.is_empty() {
            break;
        }
        let at = rng.below(bytes.len());
        match rng.below(8) {
            0 => bytes[at] ^= 1 << rng.below(8),
            1 => bytes[at] = *rng.pick(SHARP),
            2 => bytes.insert(at, *rng.pick(SHARP)),
            3 => {
                let end = (at + 1 + rng.below(4)).min(bytes.len());
                bytes.drain(at..end);
            }
            4 => {
                let end = (at + 1 + rng.below(40)).min(bytes.len());
                let copy = bytes[at..end].to_vec();
                bytes.splice(at..at, copy);
            }
            5 => bytes.truncate(at),
            6 => {
                let count = 1 + rng.below(6);
                let noise = rng.bytes(count);
                bytes.splice(at..at, noise);
            }
            _ => bytes[at] = rng.next() as u8,
        }
    }
    bytes
}

const REQUESTS: &[&str] = &[
    "GET / HTTP/1.1\r\nHost: a\r\n\r\n",
    "GET /a/b/../c%20d?x=1&y=%C3%B1+z HTTP/1.1\r\nHost: example.com:8080\r\nAccept: */*\r\nCookie: a=1; b=2\r\n\r\n",
    "POST /form HTTP/1.1\r\nHost: a\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 11\r\n\r\nname=a+b%21",
    "PUT /x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\nExpect: 100-continue\r\n\r\n4\r\nWiki\r\n5;e=1\r\npedia\r\n0\r\nT: 1\r\n\r\n",
    "HEAD http://example.org/a?b HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
    "OPTIONS * HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n",
    "\r\nDELETE /users/42 HTTP/1.1\r\nHost: a\r\nContent-Length: 0\r\nContent-Length: 0\r\n\r\n",
    "GET /chat HTTP/1.1\r\nHost: a\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
];

/// What must be true of every request that the parser gives.
fn sound_request(request: &Request, limits: &Limits) {
    assert!(request.path == "*" || request.path.starts_with('/'), "{request:?}");
    assert!(!request.path.contains('\0') && !request.path.split(['/', '\\']).any(|piece| piece == ".."), "{request:?}");
    assert!(!request.path.split('/').any(|piece| piece == "."), "{request:?}");
    assert!(request.target.len() <= limits.request_line && request.body.len() <= limits.body && request.headers.len() <= limits.headers);
    assert!(request.headers.iter().map(|(name, value)| name.len() + value.len()).sum::<usize>() <= limits.header_bytes);
    for (name, value) in request.headers.iter() {
        assert!(is_token(name.as_bytes()) && !value.contains(['\r', '\n', '\0']), "{name:?}: {value:?}");
    }
}

/// Everything that a connection with these bytes gives: its requests, and the refusal that ended it, if any.
/// `piece` says how many bytes come next. Checks progress and kept memory after every call.
fn requests(bytes: &[u8], limits: Limits, mut piece: impl FnMut() -> usize) -> (Vec<Request>, Option<Refusal>) {
    let most_kept = limits.request_line.max(limits.header_bytes).max(MAX_CHUNK_LINE) + 2 + limits.header_bytes + limits.body;
    let mut parser = Parser::new(limits);
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let end = at.saturating_add(piece().max(1)).min(bytes.len());
        let mut rest = &bytes[at..end];
        while !rest.is_empty() {
            match parser.feed(rest) {
                Ok(Step::Done { request, used }) => {
                    // A request always uses at least one byte of the call that completes it, so the loop of a caller ends
                    assert!((1..=rest.len()).contains(&used));
                    assert!(parser.is_idle());
                    sound_request(&request, &limits);
                    found.push(request);
                    rest = &rest[used..];
                }
                Ok(_) => rest = &[],
                Err(refusal) => {
                    assert!(matches!(refusal.status, 400 | 413 | 414 | 431 | 501 | 505), "{refusal:?}");
                    assert!(!refusal.reason.is_empty() && !refusal.reason.contains(['\r', '\n']), "{refusal:?}");
                    assert_eq!(parser.held(), 0);
                    assert!(refusal.response().to_bytes(&crate::response::Context::closing()).is_ok());
                    return (found, Some(refusal));
                }
            }
            assert!(parser.held() <= most_kept, "{} bytes kept, the limits allow {most_kept}", parser.held());
        }
        at = end;
    }
    (found, None)
}

/// The same bytes whole, in random pieces and byte by byte give the same.
fn requests_every_way(bytes: &[u8], limits: Limits, rng: &mut Rng) {
    let whole = requests(bytes, limits, || usize::MAX);
    assert_eq!(requests(bytes, limits, || 1), whole, "byte by byte: {:?}", String::from_utf8_lossy(bytes));
    assert_eq!(requests(bytes, limits, || 1 + rng.below(9)), whole, "in pieces: {:?}", String::from_utf8_lossy(bytes));
}

fn tight() -> Limits {
    Limits { request_line: 48, header_bytes: 96, headers: 4, body: 16 }
}

#[test]
fn random_bytes_never_break_the_request_parser() {
    let mut rng = Rng(0x5EED_0001);
    for round in 0..3000 {
        let length = rng.below(200);
        let mut bytes = rng.bytes(length);
        if round % 2 == 0 {
            // Half of them are made of the bytes that matter
            bytes = (0..length).map(|_| *rng.pick(SHARP)).collect();
        }
        requests_every_way(&bytes, if round % 3 == 0 { tight() } else { Limits::default() }, &mut rng);
    }
}

#[test]
fn damaged_requests_never_break_the_request_parser() {
    let mut rng = Rng(0x5EED_0002);
    let mut complete = 0;
    for round in 0..6000 {
        // One to three requests on the connection, and then the damage
        let mut bytes = Vec::new();
        for _ in 0..=rng.below(3) {
            bytes.extend_from_slice(rng.pick(REQUESTS).as_bytes());
        }
        let bytes = damage(&bytes, &mut rng);
        let limits = if round % 4 == 0 { tight() } else { Limits::default() };
        requests_every_way(&bytes, limits, &mut rng);
        complete += requests(&bytes, limits, || usize::MAX).0.len();
    }
    // The damage is small enough that much still gets through: the test reaches past the first line
    assert!(complete > 1000, "{complete}");
    for good in REQUESTS {
        assert_eq!(requests(good.as_bytes(), Limits::default(), || usize::MAX).1, None, "{good}");
    }
}

/// A sender that never ends a line or a body is stopped at the limit, and nothing of it is kept.
#[test]
fn endless_input_is_stopped_at_the_limit() {
    let endless = |start: &str, more: &[u8], status: u16| {
        let mut parser = Parser::new(Limits::default());
        assert!(matches!(parser.feed(start.as_bytes()), Ok(Step::More | Step::Expects)), "{start}");
        let most_kept = Limits::default().header_bytes + Limits::default().body + 16 * 1024;
        for _ in 0..100_000 {
            match parser.feed(more) {
                Ok(_) => assert!(parser.held() <= most_kept),
                Err(refusal) => {
                    assert_eq!((refusal.status, parser.held()), (status, 0));
                    return;
                }
            }
        }
        panic!("never refused: {start}");
    };
    endless("GET /", &[b'a'; 1000], 414);
    endless("GET / HTTP/1.1\r\nX: ", &[b'a'; 1000], 431);
    endless("GET / HTTP/1.1\r\n", b"X: 1\r\n", 431);
    endless("POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n", b"400\r\n", 400);
    endless("POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n", &[b"10\r\n" as &[u8], &[b'a'; 16], b"\r\n"].concat(), 413);
    endless("POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n1;", &[b'x'; 100], 400);
    endless("POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n", b"T: 1\r\n", 431);
    // Empty lines before a request are passed over without end, and cost nothing
    let mut parser = Parser::new(Limits::default());
    for _ in 0..10_000 {
        assert_eq!(parser.feed(b"\r\n\r\n\r\n"), Ok(Step::More));
        assert!(parser.is_idle() && parser.held() == 0);
    }
}

/// Frames that a client could send, as one stream.
fn frames(rng: &mut Rng) -> Vec<u8> {
    let mut out = Vec::new();
    let mut open = false;
    for _ in 0..1 + rng.below(6) {
        let short = rng.below(20);
        let payload: Vec<u8> = match rng.below(3) {
            0 => rng.bytes(short),
            1 => "añ😀 text".as_bytes()[..rng.below(13)].to_vec(),
            _ => vec![b'x'; rng.below(300)],
        };
        let key = Some([rng.next() as u8, rng.next() as u8, rng.next() as u8, rng.next() as u8]);
        let (fin, opcode) = match rng.below(8) {
            0 => (true, Opcode::Ping),
            1 => (true, Opcode::Pong),
            2 => (true, Opcode::Close),
            3 | 4 if open => (rng.below(2) == 0, Opcode::Continuation),
            5 => (rng.below(2) == 0, Opcode::Binary),
            _ => (rng.below(2) == 0, Opcode::Text),
        };
        let payload = if opcode.is_control() { payload[..payload.len().min(MAX_CONTROL)].to_vec() } else { payload };
        if !opcode.is_control() {
            open = !fin;
        }
        out.extend(write_frame(fin, opcode, &payload, key).unwrap());
    }
    out
}

/// Everything that a connection with these bytes gives. Checks progress, kept memory, and that what is sent back is frames.
fn conversation(role: Role, max: usize, bytes: &[u8], mut piece: impl FnMut() -> usize) -> (Vec<Event>, Vec<u8>, bool) {
    let other = if role == Role::Server { Role::Client } else { Role::Server };
    let mut connection = Connection::new(role, max);
    let (mut buffer, mut events, mut sent) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = 0;
    while at < bytes.len() {
        let end = at.saturating_add(piece().max(1)).min(bytes.len());
        buffer.extend_from_slice(&bytes[at..end]);
        at = end;
        loop {
            let outcome = connection.read(&buffer, NO_KEY);
            assert!(outcome.used <= buffer.len());
            buffer.drain(..outcome.used);
            match &outcome.event {
                Some(Event::Text(text)) => assert!(text.len() <= max),
                Some(Event::Binary(data)) => assert!(data.len() <= max),
                Some(Event::Ping(data) | Event::Pong(data)) => assert!(data.len() <= MAX_CONTROL),
                Some(Event::Close { reason, .. }) => assert!(reason.len() <= MAX_CONTROL - 2),
                Some(Event::Fault(fault)) => assert!(outcome.close && matches!(fault.code(), 1002 | 1007 | 1009)),
                None => {}
            }
            // What goes back is whole frames that the other side accepts
            let mut reply = outcome.send.as_slice();
            while !reply.is_empty() {
                let (frame, used) = parse_frame(reply, other, MAX_CONTROL).unwrap().expect("a whole frame");
                assert!(frame.opcode.is_control() && frame.fin);
                reply = &reply[used..];
            }
            sent.extend(outcome.send);
            events.extend(outcome.event);
            if outcome.close {
                assert!(connection.is_closed());
                return (events, sent, true);
            }
            if outcome.used == 0 {
                // More is asked for only while a frame can still fit: so the buffer of a caller has a limit
                assert!(buffer.len() < 14 + max.max(MAX_CONTROL), "{} bytes wait and nothing is taken", buffer.len());
                break;
            }
        }
    }
    (events, sent, false)
}

fn conversation_every_way(role: Role, max: usize, bytes: &[u8], rng: &mut Rng) -> (Vec<Event>, Vec<u8>, bool) {
    let whole = conversation(role, max, bytes, || usize::MAX);
    assert_eq!(conversation(role, max, bytes, || 1), whole, "byte by byte: {bytes:?}");
    assert_eq!(conversation(role, max, bytes, || 1 + rng.below(9)), whole, "in pieces: {bytes:?}");
    whole
}

#[test]
fn random_bytes_never_break_a_websocket() {
    let mut rng = Rng(0x5EED_0003);
    for round in 0..3000 {
        let length = rng.below(120);
        let mut bytes = rng.bytes(length);
        if round % 2 == 0 {
            // Often a good first byte and a short length, so that more than the first check is reached
            for (at, byte) in bytes.iter_mut().enumerate().take(2) {
                *byte = if at == 0 { *rng.pick(&[0x81, 0x82, 0x01, 0x02, 0x80, 0x00, 0x88, 0x89, 0x8a]) } else { *byte | 0x80 };
            }
        }
        let role = if round % 3 == 0 { Role::Client } else { Role::Server };
        conversation_every_way(role, *rng.pick(&[0, 16, 1000]), &bytes, &mut rng);
    }
}

#[test]
fn damaged_frames_never_break_a_websocket() {
    let mut rng = Rng(0x5EED_0004);
    let (mut messages, mut faults) = (0, 0);
    for round in 0..4000 {
        let good = frames(&mut rng);
        let bytes = if round % 4 == 0 { good } else { damage(&good, &mut rng) };
        let (events, _, _) = conversation_every_way(Role::Server, *rng.pick(&[64, 2000]), &bytes, &mut rng);
        messages += events.iter().filter(|event| matches!(event, Event::Text(_) | Event::Binary(_))).count();
        faults += events.iter().filter(|event| matches!(event, Event::Fault(_))).count();
    }
    // Both ways are walked: messages that get through, and faults
    assert!(messages > 500 && faults > 500, "{messages} messages, {faults} faults");
}

/// A sender of fragments without end is stopped at the limit of a message.
#[test]
fn endless_fragments_are_stopped_at_the_limit() {
    let mut connection = Connection::new(Role::Server, 1000);
    let first = write_frame(false, Opcode::Binary, &[1; 100], Some([1, 2, 3, 4])).unwrap();
    let next = write_frame(false, Opcode::Continuation, &[1; 100], Some([1, 2, 3, 4])).unwrap();
    assert_eq!(connection.read(&first, NO_KEY).used, first.len());
    for count in 1.. {
        let outcome = connection.read(&next, NO_KEY);
        if outcome.close {
            assert_eq!((count, outcome.event), (10, Some(Event::Fault(crate::frame::Fault::TooBig))));
            break;
        }
        assert!(count < 10);
    }
}

#[test]
fn random_text_never_breaks_the_small_parsers() {
    let mut rng = Rng(0x5EED_0005);
    let routes = Routes::build(vec![("GET /", 0), ("GET /a/{x}", 1), ("POST /a/{x}/b", 2), ("GET /f/{rest...}", 3)]).unwrap();
    for _ in 0..5000 {
        let bytes: Vec<u8> = (0..rng.below(60)).map(|_| if rng.below(4) == 0 { rng.next() as u8 } else { *rng.pick(SHARP) }).collect();
        let text = String::from_utf8_lossy(&bytes).to_string();
        if let Ok(decoded) = percent_decode(&bytes, rng.below(2) == 0) {
            assert!(decoded.len() <= bytes.len());
        }
        if let Ok(pairs) = parse_form(&bytes) {
            assert!(pairs.len() <= bytes.len());
        }
        for (name, _) in parse_cookies(&text) {
            assert!(is_token(name.as_bytes()));
        }
        if let Some(decoded) = base64_decode(&text) {
            assert_eq!(base64_encode(&decoded), text);
        }
        assert_eq!(base64_decode(&base64_encode(&bytes)), Some(bytes.clone()));
        if let Found::Match { params, .. } = routes.find(crate::request::Method::Get, &text) {
            assert!(params.iter().all(|(_, value)| !value.is_empty()));
        }
        let _ = client_check(&bytes, [7; 16], &["chat"]);
        let _ = client_check(&[b"HTTP/1.1 101 x\r\n" as &[u8], &bytes, b"\r\n\r\n"].concat(), [7; 16], &["chat"]);
        let _ = Routes::build(vec![(text.as_str(), ()), ("GET /a", ())]);
        let _ = crate::response::http_date(rng.next());
    }
}
