//! What the bytes of the web mean: requests and answers of HTTP/1.1, routes, forms, cookies, and WebSocket.
//!
//! This crate knows no socket and nothing of the language. Bytes come in, values come out, and bytes go out. Whoever has a
//! socket joins the two: it reads bytes, gives them to a parser here, and sends what a writer here hands back. So the same
//! code serves a real server, a test, and a page that has its bytes in memory. It has no dependency, no thread, no clock
//! and no randomness: a time and a random key come in as arguments.
//!
//! # A server of HTTP
//!
//! The loop that a server writes around the crate: read bytes, parse, route, answer. Here the bytes are in memory.
//!
//! ```
//! use tanda_web::request::{Limits, Parser, Step};
//! use tanda_web::response::{Context, Response, CONTINUE};
//! use tanda_web::route::{Found, Routes};
//!
//! // Built once. A pattern that is wrong is an error here, and not when a request comes.
//! let routes = Routes::build(vec![("GET /users/{id}", "show"), ("POST /users", "create")]).unwrap();
//!
//! // What a socket would give, in the pieces in which it happened to come: two requests on one connection.
//! let arriving: [&[u8]; 3] = [
//!     b"GET /users/42 HTTP/1.1\r\nHo",
//!     b"st: example.com\r\n\r\nPOST /users HTTP/1.1\r\nHost: example.com\r\nContent-Le",
//!     b"ngth: 4\r\nConnection: close\r\n\r\nNico",
//! ];
//! let mut sent: Vec<u8> = Vec::new(); // what a socket would send
//! let mut open = true; // whether the connection goes on
//!
//! let mut parser = Parser::new(Limits::default());
//! for piece in arriving {
//!     let mut rest = piece;
//!     while open && !rest.is_empty() {
//!         match parser.feed(rest) {
//!             // The request is not complete: read more
//!             Ok(Step::More) => break,
//!             // The client waits for a word before it sends its body
//!             Ok(Step::Expects) => {
//!                 sent.extend_from_slice(CONTINUE);
//!                 break;
//!             }
//!             Ok(Step::Done { request, used }) => {
//!                 // What is left belongs to the next request
//!                 rest = &rest[used..];
//!                 let answer = match routes.find(request.method, &request.path) {
//!                     Found::Match { value: &"show", params } => Response::text(200, &format!("user {}\n", params[0].1)),
//!                     Found::Match { .. } => Response::json(201, format!("{{\"bytes\":{}}}", request.body.len()).into_bytes()),
//!                     // 404, or 405 with the header Allow
//!                     nothing => nothing.response().unwrap(),
//!                 };
//!                 // The time comes from the caller: seconds since 1970
//!                 let written = answer.to_bytes(&Context::of(&request).at(784111777)).unwrap();
//!                 sent.extend_from_slice(&written.bytes);
//!                 open = written.keep_alive;
//!             }
//!             // A request that cannot be read is answered with its status, and the connection closes
//!             Err(refusal) => {
//!                 sent.extend_from_slice(&refusal.response().to_bytes(&Context::closing()).unwrap().bytes);
//!                 open = false;
//!             }
//!         }
//!     }
//! }
//!
//! let sent = String::from_utf8(sent).unwrap();
//! let first = "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nDate: Sun, 06 Nov 1994 08:49:37 GMT\r\n\
//!              Content-Length: 8\r\n\r\nuser 42\n";
//! let second = "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nDate: Sun, 06 Nov 1994 08:49:37 GMT\r\n\
//!               Connection: close\r\nContent-Length: 11\r\n\r\n{\"bytes\":4}";
//! assert_eq!(sent, format!("{first}{second}"));
//! assert!(!open);
//! ```
//!
//! # A server of WebSocket
//!
//! A request that asks for it is answered with the handshake, and from then on the bytes are frames.
//!
//! ```
//! use tanda_web::conn::{Connection, Event, Out, NO_KEY};
//! use tanda_web::frame::{write_frame, Opcode, Role, MAX_MESSAGE};
//! use tanda_web::handshake::{accept, is_upgrade};
//! use tanda_web::request::{parse, Limits, Step};
//! use tanda_web::response::Context;
//!
//! let opening = b"GET /chat HTTP/1.1\r\nHost: example.com\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
//!                 Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
//! let Ok(Step::Done { request, .. }) = parse(opening, &Limits::default()) else { panic!() };
//! assert!(is_upgrade(&request));
//! let answer = accept(&request, None).unwrap().to_bytes(&Context::of(&request)).unwrap();
//! assert!(String::from_utf8(answer.bytes).unwrap().contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"));
//!
//! // What the client sends next: a text, a ping and its close. A client masks its frames with keys of its own.
//! let mut arriving = write_frame(true, Opcode::Text, b"hello", Some([1, 2, 3, 4])).unwrap();
//! arriving.extend(write_frame(true, Opcode::Ping, b"", Some([5, 6, 7, 8])).unwrap());
//! arriving.extend(write_frame(true, Opcode::Close, &[0x03, 0xe8], Some([9, 9, 9, 9])).unwrap());
//!
//! let mut connection = Connection::new(Role::Server, MAX_MESSAGE);
//! let mut buffer: Vec<u8> = Vec::new(); // what came and is not used yet
//! let mut sent: Vec<u8> = Vec::new();
//! let mut heard = Vec::new();
//! for piece in arriving.chunks(3) {
//!     buffer.extend_from_slice(piece);
//!     loop {
//!         let outcome = connection.read(&buffer, NO_KEY);
//!         buffer.drain(..outcome.used);
//!         // The pong and the answer to a close are made by the connection
//!         sent.extend(outcome.send);
//!         match outcome.event {
//!             Some(Event::Text(text)) => {
//!                 sent.extend(connection.send(Out::Text(&text.to_uppercase()), NO_KEY).unwrap());
//!                 heard.push(text);
//!             }
//!             Some(Event::Close { code, .. }) => assert_eq!(code, Some(1000)),
//!             _ => {}
//!         }
//!         if outcome.close || outcome.used == 0 {
//!             break;
//!         }
//!     }
//! }
//! assert_eq!(heard, ["hello"]);
//! assert!(connection.is_closed());
//! // An echo in capitals, a pong, and the close with the same code
//! assert_eq!(sent, [&[0x81, 5][..], b"HELLO", &[0x8a, 0], &[0x88, 2, 0x03, 0xe8]].concat());
//! ```
//!
//! # The parts
//!
//! - [`request`]: a parser that is fed bytes and gives a request, a wish for more, or a refusal with its status
//!   (400, 413, 414, 431, 501, 505). It follows RFC 9110 and RFC 9112, and each rule names its section. Limits are named
//!   constants in [`request::Limits`].
//! - [`response`]: status, headers and body to bytes, a stream with chunks, and helpers for text, JSON and redirects.
//! - [`route`]: a table of patterns such as `GET /users/{id}` and `GET /files/{rest...}`, with 404 and 405.
//! - [`multipart`]: `multipart/form-data` of RFC 7578, with limits on the parts, each file and the headers of each.
//! - [`form`] and [`cookie`]: `application/x-www-form-urlencoded`, `Cookie`, and `Set-Cookie` with its parts checked.
//! - [`handshake`], [`frame`] and [`conn`]: WebSocket of RFC 6455 for a server, and for a client with keys that the caller
//!   gives. [`hash`] has the SHA-1 and the base64 that the handshake needs.
//!
//! # Where it is strict, and what it decides
//!
//! Where two programs could disagree about where a request ends, the request is refused with 400: `Content-Length` together
//! with `Transfer-Encoding`, several lengths that differ, a length that is not only digits, a space before the colon of a
//! header, a folded header line, a line that ends with LF alone, a CR alone, a size of a chunk that is not plain
//! hexadecimal digits, and bytes after a chunk that its size does not cover. `Transfer-Encoding` in HTTP/1.0 is refused too.
//!
//! - A line ends with CR LF. RFC 9112 lets a reader take LF alone. This one does not.
//! - The same `Content-Length` twice is accepted, as RFC 9110, 8.6 allows.
//! - Trailers after a chunked body are checked as header lines, count against the limits of headers, and are dropped.
//! - Extensions of a chunk are checked for control characters and ignored.
//! - A value of a header has to be UTF-8, because it becomes text. Other bytes above 127 are refused with 400.
//! - The path is percent-decoded and then its `.` and `..` are resolved. A path that would leave the root, a NUL, and bytes
//!   that are not UTF-8 are 400. A `%2F` becomes a slash like any other: who needs the difference reads `Request::target`.
//! - The versions are HTTP/1.0 and HTTP/1.1. Anything else that looks like a version, also HTTP/1.2, is 505.
//! - An `Expect` with another word than `100-continue` is ignored and not answered with 417.
//! - Close codes 1012 to 1014 are accepted, though RFC 6455 does not have them: they were registered after it.
//!
//! # What it does not do
//!
//! Compression (also `permessage-deflate` of WebSocket), ranges, the headers of caching, HTTP/2,
//! and TLS. Encryption is never written here: it comes from the system or from a library that experts maintain. It parses
//! no answers of HTTP for a client, apart from the one answer of the handshake of WebSocket. It reads no JSON: a body is
//! bytes. A request is given when it is complete, with its whole body in memory, up to the limit: there is no way to read
//! a body in pieces. Messages of WebSocket are sent in one frame.
//!
//! # What was tried and what not
//!
//! Tried: the tests of this crate. Every example is fed whole and split at every byte. The limits are tried at the limit
//! and one more. The examples of RFC 9110, 9112, 6265 and 6455 and the vectors of RFC 3174 and RFC 4648 are among them.
//! A generator with a fixed seed feeds random bytes and damaged good messages, and checks that nothing panics, that every
//! call makes progress, and that no more is kept than the limits allow. What the crate writes, it reads back.
//!
//! Tried once by hand, and not kept as a test here, because it needs Python and a library: with bytes in memory, h11 and
//! the `http.client` of Python read answers that this crate wrote, and wrote requests that this crate read. Damaged
//! requests were given to h11 and to this crate, to see that both find the same requests where both accept. This crate
//! refuses more than h11 does: most often `Content-Length` together with `Transfer-Encoding`, then methods that it does not
//! know, values of headers that are not UTF-8, and lines that end with LF alone.
//!
//! Not tried: a real socket, a browser, and any other server, client or proxy at the other end of a connection. The
//! frames of WebSocket met no other implementation at all. Nothing here was measured for speed. The Autobahn test suite,
//! with which implementations of WebSocket are usually compared, was not run.
#![deny(unsafe_code)]

pub mod conn;
pub mod cookie;
pub mod form;
pub mod frame;
pub mod handshake;
pub mod hash;
pub mod multipart;
pub mod request;
pub mod response;
pub mod route;

#[cfg(test)]
mod tests;
