//! Answers: what is written, what is never written, and who stays.
use crate::request::{parse, Limits, Refusal, Request, Step};
use crate::response::{http_date, reason, Context, Response, WriteError, CONTINUE};

fn request(text: &str) -> Request {
    match parse(text.as_bytes(), &Limits::default()) {
        Ok(Step::Done { request, .. }) => request,
        other => panic!("{other:?}"),
    }
}

fn get() -> Context {
    Context::of(&request("GET / HTTP/1.1\r\nHost: a\r\n\r\n"))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn a_text_answer_byte_for_byte() {
    let written = Response::text(200, "hola\n").to_bytes(&get()).unwrap();
    assert_eq!(text(&written.bytes), "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 5\r\n\r\nhola\n");
    assert!(written.keep_alive);
}

#[test]
fn content_length_is_that_of_the_body() {
    for body in ["", "a", "añ", &"x".repeat(70_000)] {
        let written = Response::text(200, body).to_bytes(&get()).unwrap();
        let all = text(&written.bytes);
        let (head, rest) = all.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(&format!("\r\nContent-Length: {}", body.len())), "{head}");
        assert_eq!(rest, body);
    }
    // The caller never writes it, nor the other two that the crate owns
    for name in ["Content-Length", "content-length", "Transfer-Encoding", "Date"] {
        assert_eq!(Response::new(200).with(name, "1").unwrap_err(), WriteError::Reserved(name.to_string()));
    }
}

/// The date of RFC 9110, 5.6.7.
#[test]
fn the_date_comes_from_the_caller() {
    assert_eq!(http_date(784111777), "Sun, 06 Nov 1994 08:49:37 GMT");
    assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
    assert_eq!(http_date(951782400), "Tue, 29 Feb 2000 00:00:00 GMT");
    assert_eq!(http_date(4102444799), "Thu, 31 Dec 2099 23:59:59 GMT");
    let without = Response::new(200).to_bytes(&get()).unwrap();
    assert!(!text(&without.bytes).to_lowercase().contains("date"));
    let with = Response::new(200).to_bytes(&get().at(784111777)).unwrap();
    assert!(text(&with.bytes).contains("\r\nDate: Sun, 06 Nov 1994 08:49:37 GMT\r\n"));
}

#[test]
fn bad_names_and_values_are_never_written() {
    for value in ["a\rb", "a\nb", "a\r\nSet-Cookie: x=1", "a\0b", "a\x01b", "a\x7fb", "\x1b[0m"] {
        assert_eq!(Response::new(200).with("X-A", value).unwrap_err(), WriteError::HeaderValue("X-A".to_string()));
    }
    for name in ["", "X A", "X:A", "X\r\nY", "X\0", "é", "X\n"] {
        assert!(matches!(Response::new(200).with(name, "v"), Err(WriteError::HeaderName(_))), "{name:?}");
    }
    assert!(Response::redirect(302, "/a\r\nX: 1").is_err());
    assert!(Response::new(200).with("X-A", "a\tb é").is_ok());
    let mut answer = Response::new(200);
    assert!(answer.set("X-A", "a\nb").is_err());
    assert!(answer.headers().is_empty());
    for status in [0, 99, 1000, 65535] {
        assert_eq!(Response::new(status).to_bytes(&get()).unwrap_err(), WriteError::Status(status));
    }
    let name = || "X".to_string();
    let errors = [
        WriteError::Status(99),
        WriteError::HeaderName(name()),
        WriteError::HeaderValue(name()),
        WriteError::Reserved(name()),
        WriteError::Body(204),
        WriteError::Redirect(200),
        WriteError::StreamWithBody,
    ];
    for error in errors {
        assert!(!error.to_string().is_empty() && !error.to_string().contains('\n'));
    }
}

#[test]
fn with_adds_and_set_replaces() {
    let mut answer = Response::new(200).with("Set-Cookie", "a=1").unwrap().with("set-cookie", "b=2").unwrap();
    assert_eq!(answer.headers().len(), 2);
    assert_eq!(answer.header("SET-COOKIE"), Some("a=1"));
    answer.set("Set-Cookie", "c=3").unwrap();
    assert_eq!(answer.headers(), [("Set-Cookie".to_string(), "c=3".to_string())]);
    assert_eq!(answer.header("none"), None);
}

/// RFC 9110, 9.3.2: HEAD has the headers of GET and no body.
#[test]
fn head_has_the_length_and_no_body() {
    let head = Context::of(&request("HEAD / HTTP/1.1\r\nHost: a\r\n\r\n"));
    let written = Response::text(200, "hello").to_bytes(&head).unwrap();
    assert!(text(&written.bytes).ends_with("Content-Length: 5\r\n\r\n"));
}

/// RFC 9110, 6.4.1 and 8.6: no body and no length with 1xx and 204, no body with 304.
#[test]
fn some_statuses_have_no_body() {
    for status in [204, 304, 101, 100] {
        let written = Response::new(status).to_bytes(&get()).unwrap();
        let all = text(&written.bytes);
        assert!(all.ends_with("\r\n\r\n") && !all.contains("Content-Length"), "{all}");
        let mut with_body = Response::new(status);
        with_body.body = b"x".to_vec();
        assert_eq!(with_body.to_bytes(&get()).unwrap_err(), WriteError::Body(status));
        assert_eq!(Response::new(status).stream(&get()).unwrap_err(), WriteError::Body(status));
    }
    assert!(text(&Response::new(200).to_bytes(&get()).unwrap().bytes).contains("Content-Length: 0\r\n"));
}

/// RFC 9112, 9.3 and 9.6.
#[test]
fn who_stays_follows_from_the_request_and_the_answer() {
    let of = |request_text: &str, answer: Response| {
        let written = answer.to_bytes(&Context::of(&request(request_text))).unwrap();
        (written.keep_alive, text(&written.bytes))
    };
    let (stays, all) = of("GET / HTTP/1.1\r\nHost: a\r\n\r\n", Response::new(200));
    assert!(stays && !all.contains("Connection"));
    let (stays, all) = of("GET / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n", Response::new(200));
    assert!(!stays && all.contains("\r\nConnection: close\r\n"));
    let (stays, all) = of("GET / HTTP/1.1\r\nHost: a\r\n\r\n", Response::new(200).with("Connection", "close").unwrap());
    assert!(!stays && all.matches("Connection").count() == 1);
    let (stays, all) = of("GET / HTTP/1.0\r\n\r\n", Response::new(200));
    assert!(!stays && all.contains("\r\nConnection: close\r\n"));
    let (stays, all) = of("GET / HTTP/1.0\r\nConnection: keep-alive\r\n\r\n", Response::new(200));
    assert!(stays && all.contains("\r\nConnection: keep-alive\r\n"));
    // An answer that names something else in Connection still says close when the client goes
    let (stays, all) =
        of("GET / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n", Response::new(200).with("Connection", "X-Thing").unwrap());
    assert!(!stays && all.contains("Connection: X-Thing\r\n") && all.contains("Connection: close\r\n"));
    let closing = Response::new(400).to_bytes(&Context::closing()).unwrap();
    assert!(!closing.keep_alive && text(&closing.bytes).contains("Connection: close"));
}

#[test]
fn the_helpers() {
    let json = Response::json(201, b"{\"a\":1}".to_vec());
    assert_eq!((json.status, json.header("content-type"), json.body.as_slice()), (201, Some("application/json"), &b"{\"a\":1}"[..]));
    let moved = Response::redirect(308, "/new?a=1").unwrap();
    assert_eq!((moved.status, moved.header("Location")), (308, Some("/new?a=1")));
    for status in [301, 302, 303, 307, 308] {
        assert!(Response::redirect(status, "/x").is_ok());
    }
    for status in [200, 300, 304, 404] {
        assert_eq!(Response::redirect(status, "/x").unwrap_err(), WriteError::Redirect(status));
    }
    assert!(Response::redirect(302, "").is_err());
    assert_eq!(CONTINUE, b"HTTP/1.1 100 Continue\r\n\r\n");
}

/// RFC 9110, 15.
#[test]
fn the_standard_reasons() {
    for (status, words) in [
        (100, "Continue"),
        (101, "Switching Protocols"),
        (200, "OK"),
        (201, "Created"),
        (204, "No Content"),
        (301, "Moved Permanently"),
        (304, "Not Modified"),
        (400, "Bad Request"),
        (404, "Not Found"),
        (405, "Method Not Allowed"),
        (413, "Content Too Large"),
        (414, "URI Too Long"),
        (426, "Upgrade Required"),
        (431, "Request Header Fields Too Large"),
        (500, "Internal Server Error"),
        (501, "Not Implemented"),
        (505, "HTTP Version Not Supported"),
    ] {
        assert_eq!(reason(status), words);
    }
    assert_eq!(reason(299), "");
    assert!(text(&Response::new(299).to_bytes(&get()).unwrap().bytes).starts_with("HTTP/1.1 299 \r\n"));
}

/// RFC 9112, 7.1.
#[test]
fn a_stream_is_chunked() {
    let (head, stream) = Response::new(200).with("Content-Type", "text/event-stream").unwrap().stream(&get()).unwrap();
    assert_eq!(text(&head.bytes), "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n");
    assert!(head.keep_alive);
    assert_eq!(stream.chunk(b"hello"), b"5\r\nhello\r\n");
    assert_eq!(stream.chunk(&[7; 300])[..5], *b"12c\r\n");
    // An empty piece would end the stream, so it is nothing
    assert_eq!(stream.chunk(b""), b"");
    assert_eq!(stream.end(), b"0\r\n\r\n");
    // A body beside a stream is a mistake
    let mut both = Response::new(200);
    both.body = b"x".to_vec();
    assert_eq!(both.stream(&get()).unwrap_err(), WriteError::StreamWithBody);
}

/// RFC 9112, 6.1: no transfer coding goes to a client of HTTP/1.0. HEAD gets the head alone.
#[test]
fn a_stream_for_an_old_client_and_for_head() {
    let old = Context::of(&request("GET / HTTP/1.0\r\nConnection: keep-alive\r\n\r\n"));
    let (head, stream) = Response::new(200).stream(&old).unwrap();
    assert_eq!(text(&head.bytes), "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
    assert!(!head.keep_alive);
    assert_eq!((stream.chunk(b"hello"), stream.end()), (b"hello".to_vec(), Vec::new()));
    let asked = Context::of(&request("HEAD / HTTP/1.1\r\nHost: a\r\n\r\n"));
    let (head, stream) = Response::new(200).stream(&asked).unwrap();
    assert!(text(&head.bytes).contains("Transfer-Encoding: chunked") && head.keep_alive);
    assert_eq!((stream.chunk(b"hello"), stream.end()), (Vec::new(), Vec::new()));
}

#[test]
fn the_refusal_becomes_an_answer_that_closes() {
    let Err(refusal) = parse(b"GET / HTTP/2.0\r\n\r\n", &Limits::default()) else { panic!() };
    let answer = refusal.response();
    assert_eq!(answer.status, 505);
    assert_eq!(answer.header("connection"), Some("close"));
    assert_eq!(text(&answer.body), format!("{}\n", refusal.reason));
    let mut upgrade = Refusal::new(426, "old");
    upgrade.headers.push(("Sec-WebSocket-Version".to_string(), "13".to_string()));
    assert_eq!(upgrade.response().header("sec-websocket-version"), Some("13"));
    assert!(!refusal.response().to_bytes(&get()).unwrap().keep_alive);
}
