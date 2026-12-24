//! Requests: every example whole and split at every byte, the limits, and the smuggling cases one by one.
use crate::request::{parse, Limits, Method, Parser, Refusal, Request, Step, Version, MAX_CHUNK_LINE};

/// Feeds everything at once. A request that is not complete is a mistake of the test.
fn whole(bytes: &[u8], limits: Limits) -> Result<(Request, usize), Refusal> {
    match parse(bytes, &limits)? {
        Step::Done { request, used } => Ok((request, used)),
        other => panic!("not complete: {other:?}"),
    }
}

/// Feeds the pieces one after the other, and gives the answer in the measure of the whole.
fn pieces(parts: &[&[u8]], limits: Limits) -> Result<(Request, usize), Refusal> {
    let mut parser = Parser::new(limits);
    let mut before = 0;
    for part in parts {
        if let Step::Done { request, used } = parser.feed(part)? {
            assert!(parser.is_idle());
            return Ok((request, before + used));
        }
        before += part.len();
    }
    panic!("not complete in pieces")
}

/// The answer for these bytes. Whole, cut in two at every place, and byte by byte have to agree.
pub fn every_way_with(bytes: &[u8], limits: Limits) -> Result<(Request, usize), Refusal> {
    let answer = whole(bytes, limits);
    for cut in 0..=bytes.len() {
        assert_eq!(pieces(&[&bytes[..cut], &bytes[cut..]], limits), answer, "cut at {cut}");
    }
    let single: Vec<&[u8]> = bytes.chunks(1).collect();
    assert_eq!(pieces(&single, limits), answer, "byte by byte");
    answer
}

pub fn every_way(bytes: &[u8]) -> Result<(Request, usize), Refusal> {
    every_way_with(bytes, Limits::default())
}

fn good(bytes: &[u8]) -> Request {
    let (request, used) = every_way(bytes).unwrap();
    assert_eq!(used, bytes.len());
    request
}

/// The status of the refusal, which has one line of text.
fn status(bytes: &[u8]) -> u16 {
    status_with(bytes, Limits::default())
}

fn status_with(bytes: &[u8], limits: Limits) -> u16 {
    let refusal = every_way_with(bytes, limits).unwrap_err();
    assert!(!refusal.reason.is_empty() && !refusal.reason.contains('\n'), "{refusal:?}");
    refusal.status
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn a_simple_get() {
    let r = good(b"GET /hello HTTP/1.1\r\nHost: example.com\r\n\r\n");
    assert_eq!((r.method, r.path.as_str(), r.target.as_str(), r.version), (Method::Get, "/hello", "/hello", Version::Http11));
    assert!(r.query.is_empty() && r.body.is_empty());
    assert_eq!(r.headers.get("host"), Some("example.com"));
    assert_eq!(r.host(), Some("example.com"));
    assert!(r.keep_alive());
}

/// The first example of RFC 9110, section 3.9 (the request).
#[test]
fn the_example_of_the_rfc() {
    let r = good(b"GET /hello.txt HTTP/1.1\r\nUser-Agent: curl/7.64.1\r\nHost: www.example.com\r\nAccept-Language: en, mi\r\n\r\n");
    assert_eq!(r.path, "/hello.txt");
    let names: Vec<&str> = r.headers.iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["User-Agent", "Host", "Accept-Language"]);
    assert_eq!(r.headers.get("ACCEPT-language"), Some("en, mi"));
    assert_eq!(r.headers.len(), 3);
}

#[test]
fn every_method() {
    for (name, method) in [
        ("GET", Method::Get),
        ("HEAD", Method::Head),
        ("POST", Method::Post),
        ("PUT", Method::Put),
        ("PATCH", Method::Patch),
        ("DELETE", Method::Delete),
        ("OPTIONS", Method::Options),
    ] {
        let r = good(format!("{name} / HTTP/1.1\r\nHost: a\r\n\r\n").as_bytes());
        assert_eq!(r.method, method);
        assert_eq!(method.as_str(), name);
        assert_eq!(Method::from_name(name), Some(method));
    }
    assert_eq!(Method::from_name("get"), None);
    assert_eq!(status(b"TRACE / HTTP/1.1\r\nHost: a\r\n\r\n"), 501);
    assert_eq!(status(b"CONNECT a:80 HTTP/1.1\r\nHost: a\r\n\r\n"), 501);
    assert_eq!(status(b"get / HTTP/1.1\r\nHost: a\r\n\r\n"), 501);
    assert_eq!(status(b"G(T / HTTP/1.1\r\nHost: a\r\n\r\n"), 400);
}

#[test]
fn path_and_query_are_decoded() {
    let r = good("GET /caf%C3%A9/a%20b?q=a+b&x=%26%3D&empty=&flag&q=2 HTTP/1.1\r\nHost: a\r\n\r\n".as_bytes());
    assert_eq!(r.path, "/café/a b");
    assert_eq!(r.target, "/caf%C3%A9/a%20b?q=a+b&x=%26%3D&empty=&flag&q=2");
    assert_eq!(r.query, pairs(&[("q", "a b"), ("x", "&="), ("empty", ""), ("flag", ""), ("q", "2")]));
    assert_eq!(r.query_value("q"), Some("a b"));
    assert_eq!(r.query_value("none"), None);
    // A plus in the path is a plus
    assert_eq!(good(b"GET /a+b HTTP/1.1\r\nHost: a\r\n\r\n").path, "/a+b");
    assert_eq!(good(b"GET /? HTTP/1.1\r\nHost: a\r\n\r\n").query, vec![]);
}

#[test]
fn dots_are_resolved_and_never_leave_the_root() {
    let path =
        |target: &str| every_way(format!("GET {target} HTTP/1.1\r\nHost: a\r\n\r\n").as_bytes()).map(|r| r.0.path).map_err(|r| r.status);
    assert_eq!(path("/a/./b/../c").as_deref(), Ok("/a/c"));
    assert_eq!(path("/a/b/..").as_deref(), Ok("/a/"));
    assert_eq!(path("/a/.").as_deref(), Ok("/a/"));
    assert_eq!(path("/.").as_deref(), Ok("/"));
    assert_eq!(path("/a/%2e%2E/b").as_deref(), Ok("/b"));
    assert_eq!(path("/a//b/").as_deref(), Ok("/a//b/"));
    assert_eq!(path("/..."), Ok("/...".to_string()));
    assert_eq!(path("/.."), Err(400));
    assert_eq!(path("/a/../../etc/passwd"), Err(400));
    assert_eq!(path("/%2e%2e/secret"), Err(400));
    assert_eq!(path("/a/..%2f..%2f..%2fetc"), Err(400));
    assert_eq!(path("/a/..%5c..%5cwin"), Err(400));
    assert_eq!(path("/a/..\\..\\win"), Err(400));
}

#[test]
fn bad_paths_are_400() {
    for target in ["/a%00b", "/a%ff", "/a%2", "/a%zz", "/a%", "/a#frag", "a/b", "ftp://a/b", "http:///a", "http://u@a/b", "*", "//", ""] {
        let found = every_way(format!("GET {target} HTTP/1.1\r\nHost: a\r\n\r\n").as_bytes());
        if target == "//" {
            assert_eq!(found.unwrap().0.path, "//");
        } else {
            assert_eq!(found.unwrap_err().status, 400, "{target}");
        }
    }
    assert_eq!(status(b"GET /a?x=%zz HTTP/1.1\r\nHost: a\r\n\r\n"), 400);
    assert_eq!(status(b"GET /a?x=%ff HTTP/1.1\r\nHost: a\r\n\r\n"), 400);
    assert_eq!(status(b"GET /caf\xc3\xa9 HTTP/1.1\r\nHost: a\r\n\r\n"), 400);
    assert_eq!(status(b"GET /a\x01 HTTP/1.1\r\nHost: a\r\n\r\n"), 400);
}

#[test]
fn the_other_forms_of_the_target() {
    // RFC 9112, 3.2.2: the absolute form, and its host counts before the header
    let r = good(b"GET http://www.example.org/pub/WWW/TheProject.html?a=1 HTTP/1.1\r\nHost: other\r\n\r\n");
    assert_eq!((r.path.as_str(), r.host()), ("/pub/WWW/TheProject.html", Some("www.example.org")));
    assert_eq!(r.query, pairs(&[("a", "1")]));
    assert_eq!(good(b"GET HTTPS://a:8080 HTTP/1.1\r\nHost: a\r\n\r\n").path, "/");
    assert_eq!(good(b"GET http://a?x=1 HTTP/1.1\r\nHost: a\r\n\r\n").query, pairs(&[("x", "1")]));
    // RFC 9112, 3.2.4: the asterisk form, for OPTIONS only
    assert_eq!(good(b"OPTIONS * HTTP/1.1\r\nHost: a\r\n\r\n").path, "*");
}

#[test]
fn the_request_line_is_strict() {
    for line in [
        "GET  / HTTP/1.1",
        "GET /  HTTP/1.1",
        " GET / HTTP/1.1",
        "GET / HTTP/1.1 ",
        "GET /",
        "GET",
        "GET\t/\tHTTP/1.1",
        "GET / a HTTP/1.1",
        "GET / HTTP/1.1x",
        "GET / http/1.1",
        "GET / HTTP/11",
        "GET / HTTP/1.",
        "GET / FTP/1.1",
    ] {
        assert_eq!(status(format!("{line}\r\nHost: a\r\n\r\n").as_bytes()), 400, "{line}");
    }
    for version in ["HTTP/2.0", "HTTP/0.9", "HTTP/1.2", "HTTP/3.0"] {
        assert_eq!(status(format!("GET / {version}\r\nHost: a\r\n\r\n").as_bytes()), 505, "{version}");
    }
    // The version is looked at before the method
    assert_eq!(status(b"BREW / HTTP/2.0\r\nHost: a\r\n\r\n"), 505);
}

#[test]
fn line_ends_are_cr_lf_and_nothing_else() {
    assert_eq!(status(b"GET / HTTP/1.1\nHost: a\n\n"), 400);
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: a\n\r\n"), 400);
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: a\r\nX: a\rb\r\n\r\n"), 400);
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: a\r\r\n\r\n"), 400);
    assert_eq!(status(b"GET /\r HTTP/1.1\r\nHost: a\r\n\r\n"), 400);
    assert_eq!(status(b"\nGET / HTTP/1.1\r\nHost: a\r\n\r\n"), 400);
    // The reason names the line end, and not what the line would have meant with it
    let reason = |bytes: &[u8]| every_way(bytes).unwrap_err().reason;
    assert!(reason(b"GET / HTTP/1.1\r\nHost: a\r\nX: a\rb\r\n\r\n").contains("CR that no LF follows"));
    assert!(reason(b"GET / HTTP/1.1\r\nHost: a\n\r\n").contains("LF alone"));
}

/// RFC 9112, 2.2: empty lines before the request line are passed over, and count as used.
#[test]
fn empty_lines_before_a_request() {
    let bytes = b"\r\n\r\nGET / HTTP/1.1\r\nHost: a\r\n\r\n";
    let (request, used) = every_way(bytes).unwrap();
    assert_eq!((request.path.as_str(), used), ("/", bytes.len()));
    let mut parser = Parser::new(Limits::default());
    assert_eq!(parser.feed(b"\r\n\r\n"), Ok(Step::More));
    assert!(parser.is_idle());
    assert_eq!(parser.feed(b"G"), Ok(Step::More));
    assert!(!parser.is_idle());
}

#[test]
fn header_lines_are_strict() {
    let with = |line: &str| format!("GET / HTTP/1.1\r\nHost: a\r\n{line}\r\n\r\n");
    for line in ["X : 1", "X\t: 1", " X: 1", "\tfolded", ": 1", "X", "X Y: 1", "X(: 1", "X: a\0b", "X: a\x01b", "X: a\x7fb", "é: 1"] {
        assert_eq!(status(with(line).as_bytes()), 400, "{line:?}");
    }
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: a\r\nX: \xff\r\n\r\n"), 400);
    // A folded line after a header (RFC 9112, 5.2)
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: a\r\nX: 1\r\n more\r\n\r\n"), 400);
    let r = good(with("X-Thing:  \t a b\tc é \t").as_bytes());
    assert_eq!(r.headers.get("x-thing"), Some("a b\tc é"));
    assert_eq!(good(with("X-Empty:").as_bytes()).headers.get("X-Empty"), Some(""));
    assert_eq!(good(with("X:a:b").as_bytes()).headers.get("x"), Some("a:b"));
}

#[test]
fn headers_keep_order_and_repeats() {
    let r = good(b"GET / HTTP/1.1\r\nb: 1\r\nHost: a\r\nA: 2\r\nB: 3, 4\r\n\r\n");
    let all: Vec<(&str, &str)> = r.headers.iter().collect();
    assert_eq!(all, [("b", "1"), ("Host", "a"), ("A", "2"), ("B", "3, 4")]);
    assert_eq!(r.headers.get("B"), Some("1"));
    assert_eq!(r.headers.all("B").collect::<Vec<_>>(), ["1", "3, 4"]);
    assert!(r.headers.has_token("b", "4") && r.headers.has_token("B", "1") && !r.headers.has_token("b", "3, 4"));
    assert!(!r.headers.is_empty());
    assert_eq!(r.headers.get("c"), None);
}

/// RFC 9112, 3.2: a request of HTTP/1.1 has exactly one Host.
#[test]
fn host_is_required_once() {
    assert_eq!(status(b"GET / HTTP/1.1\r\n\r\n"), 400);
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: a\r\nHost: a\r\n\r\n"), 400);
    assert_eq!(status(b"GET / HTTP/1.0\r\nHost: a\r\nHost: b\r\n\r\n"), 400);
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: a b\r\n\r\n"), 400);
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: a/b\r\n\r\n"), 400);
    assert_eq!(status(b"GET / HTTP/1.1\r\nHost: u@a\r\n\r\n"), 400);
    assert_eq!(good(b"GET / HTTP/1.1\r\nHost:\r\n\r\n").host(), Some(""));
    assert_eq!(good(b"GET / HTTP/1.1\r\nHost: [::1]:8080\r\n\r\n").host(), Some("[::1]:8080"));
    let old = good(b"GET / HTTP/1.0\r\n\r\n");
    assert_eq!((old.version, old.host(), old.keep_alive()), (Version::Http10, None, false));
}

/// RFC 9112, 9.3: who stays.
#[test]
fn keep_alive_follows_version_and_connection() {
    let keep =
        |version: &str, connection: &str| good(format!("GET / HTTP/{version}\r\nHost: a\r\n{connection}\r\n").as_bytes()).keep_alive();
    assert!(keep("1.1", ""));
    assert!(!keep("1.1", "Connection: close\r\n"));
    assert!(!keep("1.1", "Connection: keep-alive, Close\r\n"));
    assert!(keep("1.1", "Connection: closed\r\n"));
    assert!(!keep("1.0", ""));
    assert!(keep("1.0", "Connection: Keep-Alive\r\n"));
    assert!(!keep("1.0", "Connection: keep-alive\r\nConnection: close\r\n"));
}

#[test]
fn a_body_with_its_length() {
    let r = good(b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 5\r\n\r\nhello");
    assert_eq!(r.body, b"hello");
    assert_eq!(good(b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 0\r\n\r\n").body, b"");
    assert_eq!(good(b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 003\r\n\r\n\r\n\0").body, b"\r\n\0");
    // Without a length there is no body (RFC 9112, 6.3, rule 7)
    let (r, used) = every_way(b"POST /x HTTP/1.1\r\nHost: a\r\n\r\nhello").unwrap();
    assert_eq!((r.body.len(), used), (0, 29));
}

#[test]
fn two_requests_in_one_buffer() {
    let first = b"POST /a HTTP/1.1\r\nHost: a\r\nContent-Length: 3\r\n\r\nabc";
    let second = b"GET /b HTTP/1.1\r\nHost: a\r\n\r\n";
    let both = [&first[..], &second[..]].concat();
    let (one, used) = every_way(&both).unwrap();
    assert_eq!((one.path.as_str(), one.body.as_slice(), used), ("/a", &b"abc"[..], first.len()));
    let (two, rest) = every_way(&both[used..]).unwrap();
    assert_eq!((two.path.as_str(), rest), ("/b", second.len()));
    // And with one parser that goes on
    let mut parser = Parser::new(Limits::default());
    let Ok(Step::Done { used, .. }) = parser.feed(&both) else { panic!() };
    let Ok(Step::Done { request, used: rest }) = parser.feed(&both[used..]) else { panic!() };
    assert_eq!((request.path.as_str(), used + rest), ("/b", both.len()));
}

// ---- Smuggling: where two programs could disagree about the end of a request ----

fn post(headers: &str, body: &str) -> Vec<u8> {
    format!("POST /x HTTP/1.1\r\nHost: a\r\n{headers}\r\n{body}").into_bytes()
}

/// RFC 9112, 6.3, rule 3.
#[test]
fn length_and_transfer_encoding_together() {
    assert_eq!(status(&post("Content-Length: 5\r\nTransfer-Encoding: chunked\r\n", "0\r\n\r\n")), 400);
    assert_eq!(status(&post("Transfer-Encoding: chunked\r\nContent-Length: 5\r\n", "0\r\n\r\n")), 400);
}

/// RFC 9110, 8.6, and RFC 9112, 6.3, rule 5.
#[test]
fn lengths_that_differ() {
    assert_eq!(status(&post("Content-Length: 5\r\nContent-Length: 6\r\n", "hello!")), 400);
    assert_eq!(status(&post("Content-Length: 5, 6\r\n", "hello!")), 400);
    assert_eq!(status(&post("Content-Length: 5,\r\n", "hello")), 400);
    assert_eq!(status(&post("Content-Length: 5\r\nContent-Length: 99999999999999999999999\r\n", "hello")), 400);
    // The same length twice means that length
    assert_eq!(good(&post("Content-Length: 5\r\nContent-Length: 5\r\n", "hello")).body, b"hello");
    assert_eq!(good(&post("Content-Length: 5, 05\r\n", "hello")).body, b"hello");
}

#[test]
fn a_length_that_is_not_only_digits() {
    for value in ["+5", "-5", "5 5", "0x5", "5.0", "five", "", "5e0", "５", " ", "5;"] {
        assert_eq!(status(&post(&format!("Content-Length: {value}\r\n"), "hello")), 400, "{value:?}");
    }
    assert_eq!(status(&post("Content-Length: 99999999999999999999999\r\n", "")), 413);
}

/// RFC 9112, 6.1 and 6.3, rule 4.
#[test]
fn transfer_encodings_other_than_chunked_alone() {
    let te = |value: &str| status(&post(&format!("Transfer-Encoding: {value}\r\n"), "0\r\n\r\n"));
    assert_eq!(te("gzip, chunked"), 501);
    assert_eq!(te("gzip"), 400);
    assert_eq!(te("chunked, gzip"), 400);
    assert_eq!(te("chunked, chunked"), 400);
    assert_eq!(te("xchunked"), 400);
    assert_eq!(te("chunked;q=1"), 400);
    assert_eq!(te(""), 400);
    assert_eq!(te("chunked,"), 400);
    assert_eq!(status(&post("Transfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n", "0\r\n\r\n")), 400);
    assert_eq!(status(&post("Transfer-Encoding: gzip\r\nTransfer-Encoding: chunked\r\n", "0\r\n\r\n")), 501);
    assert_eq!(good(&post("Transfer-Encoding: CHUNKED\r\n", "0\r\n\r\n")).body, b"");
    assert_eq!(good(&post("transfer-encoding:chunked\r\n", "0\r\n\r\n")).body, b"");
    assert_eq!(te("identity"), 400);
    assert_eq!(te("\x0bchunked"), 400);
    assert_eq!(te("chunked\x0c"), 400);
    assert_eq!(te("\"chunked\""), 400);
    // Words that only look like the header are other headers
    assert_eq!(status(&post("Transfer-Encoding : chunked\r\n", "0\r\n\r\n")), 400);
    assert_eq!(status(&post("Transfer-Encoding\t: chunked\r\n", "0\r\n\r\n")), 400);
    // RFC 9112, 6.1: not in a request of HTTP/1.0
    assert_eq!(status(b"POST / HTTP/1.0\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"), 400);
}

/// The example of RFC 9112, 7.1, without its trailer.
#[test]
fn a_chunked_body() {
    let r = good(&post("Transfer-Encoding: chunked\r\n", "4\r\nWiki\r\n5\r\npedia\r\nE\r\n in\r\n\r\nchunks.\r\n0\r\n\r\n"));
    assert_eq!(r.body, b"Wikipedia in\r\n\r\nchunks.");
    let r = good(&post("Transfer-Encoding: chunked\r\n", "a;name=value;other=\"quoted text\"\r\n0123456789\r\n000\r\n\r\n"));
    assert_eq!(r.body, b"0123456789");
}

/// Trailers are checked as header lines, and dropped (RFC 9112, 7.1.2).
#[test]
fn trailers_are_read_and_dropped() {
    let r = good(&post("Transfer-Encoding: chunked\r\n", "3\r\nabc\r\n0\r\nExpires: never\r\nX-Sum: 1\r\n\r\n"));
    assert_eq!((r.body.as_slice(), r.headers.get("expires"), r.headers.len()), (&b"abc"[..], None, 2));
    assert_eq!(status(&post("Transfer-Encoding: chunked\r\n", "0\r\nBad : 1\r\n\r\n")), 400);
    assert_eq!(status(&post("Transfer-Encoding: chunked\r\n", "0\r\n folded\r\n\r\n")), 400);
    assert_eq!(status(&post("Transfer-Encoding: chunked\r\n", "0\r\nX: 1\n\r\n")), 400);
}

#[test]
fn bad_sizes_of_chunks() {
    let chunked = |body: &str| status(&post("Transfer-Encoding: chunked\r\n", body));
    for body in [
        "\r\nabc\r\n0\r\n\r\n",
        "0x3\r\nabc\r\n0\r\n\r\n",
        "+3\r\nabc\r\n0\r\n\r\n",
        "-3\r\nabc\r\n0\r\n\r\n",
        " 3\r\nabc\r\n0\r\n\r\n",
        "3 \r\nabc\r\n0\r\n\r\n",
        "3 ;a\r\nabc\r\n0\r\n\r\n",
        "3g\r\nabc\r\n0\r\n\r\n",
        "3\nabc\r\n0\r\n\r\n",
        "3\r\nabcd\r\n0\r\n\r\n",
        "3\r\nabc\n0\r\n\r\n",
        "3\r\nabc0\r\n\r\n",
        "3;a\x01\r\nabc\r\n0\r\n\r\n",
        "11111111111111111\r\nabc\r\n0\r\n\r\n",
        "0;\x7f\r\n\r\n",
        // A line end inside of an extension would let two programs see two different bodies
        "3;a\nb\r\nabc\r\n0\r\n\r\n",
        "3;a\rb\r\nabc\r\n0\r\n\r\n",
        "3\r\nabc\r\n0 \r\n\r\n",
        "3\r\nabc\r\n\r\n0\r\n\r\n",
    ] {
        assert_eq!(chunked(body), 400, "{body:?}");
    }
    // 16 digits are a number that fits, and far over the limit of the body
    assert_eq!(chunked("ffffffffffffffff\r\nabc\r\n0\r\n\r\n"), 413);
    // The line of a size has a limit of its own
    let long = format!("3;{}\r\nabc\r\n0\r\n\r\n", "x".repeat(MAX_CHUNK_LINE - 2));
    assert_eq!(good(&post("Transfer-Encoding: chunked\r\n", &long)).body, b"abc");
    let longer = format!("3;{}\r\nabc\r\n0\r\n\r\n", "x".repeat(MAX_CHUNK_LINE - 1));
    assert_eq!(chunked(&longer), 400);
}

// ---- Limits: the limit and one more ----

fn small() -> Limits {
    Limits { request_line: 32, header_bytes: 64, headers: 4, body: 10 }
}

#[test]
fn the_limit_of_the_request_line() {
    let line = |n: usize| format!("GET /{} HTTP/1.1\r\nHost: a\r\n\r\n", "a".repeat(n - 14)).into_bytes();
    assert_eq!(every_way_with(&line(32), small()).unwrap().0.target.len(), 19);
    assert_eq!(status_with(&line(33), small()), 414);
    assert_eq!(status_with(&line(500), small()), 414);
    // Told as soon as it is known, without the end of the line
    assert_eq!(Parser::new(small()).feed(&[b'G'; 34]).unwrap_err().status, 414);
    assert_eq!(Parser::new(small()).feed(&[b'G'; 33]), Ok(Step::More));
}

#[test]
fn the_limit_of_header_bytes() {
    // "Host: a\r\n" are 9 bytes, so the other line has 55 with its end
    let with = |n: usize| format!("GET / HTTP/1.1\r\nHost: a\r\nX: {}\r\n\r\n", "v".repeat(n - 5)).into_bytes();
    assert_eq!(every_way_with(&with(55), small()).unwrap().0.headers.get("x").map(str::len), Some(50));
    assert_eq!(status_with(&with(56), small()), 431);
    assert_eq!(status_with(&with(5000), small()), 431);
    let mut parser = Parser::new(small());
    assert_eq!(parser.feed(b"GET / HTTP/1.1\r\n"), Ok(Step::More));
    assert_eq!(parser.feed(&[b'a'; 65]).unwrap_err().status, 431);
}

#[test]
fn the_limit_of_the_number_of_headers() {
    let with = |n: usize| format!("GET / HTTP/1.1\r\nHost: a\r\n{}\r\n", "X: 1\r\n".repeat(n - 1)).into_bytes();
    assert_eq!(every_way_with(&with(4), small()).unwrap().0.headers.len(), 4);
    assert_eq!(status_with(&with(5), small()), 431);
}

#[test]
fn the_limit_of_the_body() {
    let sized = |n: usize| post(&format!("Content-Length: {n}\r\n"), &"b".repeat(n));
    let limits = Limits { header_bytes: 200, ..small() };
    assert_eq!(every_way_with(&sized(10), limits).unwrap().0.body.len(), 10);
    assert_eq!(status_with(&sized(11), limits), 413);
    // Refused at the head, before one byte of the body is there
    let head = b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 11\r\n\r\n";
    assert_eq!(Parser::new(limits).feed(head).unwrap_err().status, 413);
    let chunks = |sizes: &[usize]| {
        let body: String = sizes.iter().map(|n| format!("{n:x}\r\n{}\r\n", "c".repeat(*n))).collect();
        post("Transfer-Encoding: chunked\r\n", &(body + "0\r\n\r\n"))
    };
    assert_eq!(every_way_with(&chunks(&[4, 6]), limits).unwrap().0.body.len(), 10);
    assert_eq!(status_with(&chunks(&[4, 7]), limits), 413);
    assert_eq!(status_with(&chunks(&[11]), limits), 413);
    // Trailers count with the headers
    let trailers = |n: usize| post("Transfer-Encoding: chunked\r\n", &format!("0\r\n{}\r\n", "T: 1\r\n".repeat(n)));
    assert_eq!(every_way_with(&trailers(2), limits).unwrap().0.headers.len(), 2);
    assert_eq!(status_with(&trailers(3), limits), 431);
    let wide = post("Transfer-Encoding: chunked\r\n", &format!("0\r\nT: {}\r\n\r\n", "t".repeat(200)));
    assert_eq!(status_with(&wide, limits), 431);
}

#[test]
fn limits_as_high_as_they_go_do_not_break() {
    let none = Limits { request_line: usize::MAX, header_bytes: usize::MAX, headers: usize::MAX, body: usize::MAX };
    let request = every_way_with(&post("Content-Length: 5\r\n", "hello"), none).unwrap().0;
    assert_eq!(request.body, b"hello");
    let chunked = every_way_with(&post("Transfer-Encoding: chunked\r\n", "5\r\nhello\r\n0\r\nT: 1\r\n\r\n"), none).unwrap().0;
    assert_eq!(chunked.body, b"hello");
    assert_eq!(Limits::default(), Limits { request_line: 8192, header_bytes: 32768, headers: 100, body: 1048576 });
}

#[test]
fn limits_of_zero_refuse_and_do_not_break() {
    let none = Limits { request_line: 0, header_bytes: 0, headers: 0, body: 0 };
    assert_eq!(status_with(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n", none), 414);
    let no_headers = Limits { request_line: 100, header_bytes: 0, headers: 0, body: 0 };
    assert_eq!(status_with(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n", no_headers), 431);
    assert_eq!(every_way_with(b"GET / HTTP/1.0\r\n\r\n", no_headers).unwrap().0.path, "/");
}

/// RFC 9110, 10.1.1.
#[test]
fn expect_is_told_once_before_the_body() {
    let head = b"PUT /x HTTP/1.1\r\nHost: a\r\nContent-Length: 3\r\nExpect: 100-Continue\r\n\r\n";
    let mut parser = Parser::new(Limits::default());
    assert_eq!(parser.feed(&head[..10]), Ok(Step::More));
    assert_eq!(parser.feed(&head[10..]), Ok(Step::Expects));
    assert!(!parser.is_idle());
    assert_eq!(parser.feed(b"ab"), Ok(Step::More));
    let Ok(Step::Done { request, used }) = parser.feed(b"cGET") else { panic!() };
    assert_eq!((request.body.as_slice(), used), (&b"abc"[..], 1));
    // Everything at once: nothing to tell
    let all = [&head[..], b"abc"].concat();
    assert!(matches!(parse(&all, &Limits::default()), Ok(Step::Done { .. })));
    assert_eq!(every_way(&all).unwrap().0.body, b"abc");
    // No body to wait for, another word, or HTTP/1.0: not told
    let told = |text: &str| Parser::new(Limits::default()).feed(text.as_bytes()) == Ok(Step::Expects);
    assert!(told("PUT /x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\nExpect: 100-continue\r\n\r\n"));
    assert!(!told("PUT /x HTTP/1.1\r\nHost: a\r\nContent-Length: 3\r\nExpect: other\r\n\r\n"));
    assert!(!told("PUT /x HTTP/1.0\r\nContent-Length: 3\r\nExpect: 100-continue\r\n\r\n"));
    // Too long is refused and not invited
    let big = "PUT /x HTTP/1.1\r\nHost: a\r\nContent-Length: 99999999\r\nExpect: 100-continue\r\n\r\n";
    assert_eq!(Parser::new(Limits::default()).feed(big.as_bytes()).unwrap_err().status, 413);
}

#[test]
fn after_a_refusal_the_parser_stays_refused() {
    let mut parser = Parser::new(Limits::default());
    assert_eq!(parser.feed(b"GET / HTTP/9.9\r\n").unwrap_err().status, 505);
    assert_eq!(parser.feed(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n").unwrap_err().status, 400);
    assert!(!parser.is_idle());
}

#[test]
fn nothing_and_half_a_request_need_more() {
    assert_eq!(parse(b"", &Limits::default()), Ok(Step::More));
    assert_eq!(parse(b"GET / HTTP/1.1\r\nHost: a\r\n", &Limits::default()), Ok(Step::More));
    assert_eq!(parse(b"POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\nx", &Limits::default()), Ok(Step::More));
    assert!(Parser::new(Limits::default()).is_idle());
}
