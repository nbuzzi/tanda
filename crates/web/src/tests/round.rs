//! What this crate writes, this crate reads: answers, streams, frames, and a whole conversation with bytes in memory.
use super::robust::Rng;
use crate::conn::{Connection, Event, Out};
use crate::frame::{parse_frame, write_frame, Frame, Opcode, Role, MAX_MESSAGE};
use crate::request::{header_line, parse, Limits, Step};
use crate::response::{reason, Context, Response};

/// Reads an answer back, for the tests only: the status, the headers and what follows them. Every line has to be one that
/// the reader of requests would take as a header line.
fn read_answer(bytes: &[u8]) -> (u16, Vec<(String, String)>, Vec<u8>) {
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n").expect("the head has an end");
    let head = std::str::from_utf8(&bytes[..end]).expect("the head is UTF-8");
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap();
    let status: u16 = first.strip_prefix("HTTP/1.1 ").unwrap()[..3].parse().unwrap();
    assert_eq!(first, format!("HTTP/1.1 {status} {}", reason(status)));
    let headers = lines.map(|line| header_line(line.as_bytes()).unwrap_or_else(|refusal| panic!("{line:?}: {refusal:?}"))).collect();
    (status, headers, bytes[end + 4..].to_vec())
}

/// Text made to break a header: line ends, colons, control characters, and letters that are not ASCII.
fn nasty(rng: &mut Rng, most: usize) -> String {
    let pieces = [
        "a",
        "B",
        "-",
        "x1",
        "\r",
        "\n",
        "\r\n",
        ":",
        " ",
        "\t",
        "\0",
        "é",
        "😀",
        "\x7f",
        "\x01",
        ";",
        ",",
        "=",
        "\"",
        "Set-Cookie",
        "HTTP/1.1 200 OK",
    ];
    (0..rng.below(most)).map(|_| *rng.pick(&pieces)).collect()
}

/// Whatever the name and the value are: either the header is refused, or the answer that is written has exactly the
/// headers that were asked for, and no line more. Nobody can put a second header or a second answer into a value.
#[test]
fn an_answer_is_read_back_with_exactly_its_headers() {
    let mut rng = Rng(0x5EED_0006);
    let (mut refused, mut written) = (0, 0);
    for _ in 0..4000 {
        let status = *rng.pick(&[200, 201, 204, 301, 304, 400, 404, 500, 299]);
        let mut answer = Response::new(status);
        let mut expected = Vec::new();
        for _ in 0..rng.below(5) {
            let (name, value) = if rng.below(3) == 0 {
                (nasty(&mut rng, 4), nasty(&mut rng, 6))
            } else {
                (format!("X-{}", rng.below(99)), nasty(&mut rng, 6))
            };
            match answer.clone().with(&name, &value) {
                Ok(with) => {
                    answer = with;
                    expected.push((name, value.trim_matches([' ', '\t']).to_string()));
                    written += 1;
                }
                Err(_) => refused += 1,
            }
        }
        let bodiless = matches!(status, 204 | 304);
        let length = rng.below(300);
        let body = if bodiless { Vec::new() } else { rng.bytes(length) };
        answer.body = body.clone();
        let date = if rng.below(2) == 0 { Some(rng.next() % 4_000_000_000) } else { None };
        let context = Context { head: rng.below(4) == 0, keep_alive: rng.below(2) == 0, http10: rng.below(4) == 0, date };
        let out = answer.to_bytes(&context).unwrap();
        let (read_status, headers, read_body) = read_answer(&out.bytes);
        assert_eq!(read_status, status);
        // The headers of the caller come first and unchanged, and then only what the crate adds
        assert_eq!(&headers[..expected.len()], expected.as_slice());
        let added: Vec<&str> = headers[expected.len()..].iter().map(|(name, _)| name.as_str()).collect();
        let mut allowed = Vec::new();
        allowed.extend(date.map(|_| "Date"));
        allowed.extend((!out.keep_alive || context.http10).then_some("Connection"));
        allowed.extend((!bodiless).then_some("Content-Length"));
        assert_eq!(added, allowed, "{headers:?}");
        if !bodiless {
            assert_eq!(headers.last().unwrap().1, body.len().to_string());
        }
        assert_eq!(read_body, if context.head { Vec::new() } else { body });
        assert_eq!(out.keep_alive, context.keep_alive);
    }
    assert!(refused > 1000 && written > 1000, "{refused} refused, {written} written");
}

/// The chunks that a stream writes are what the reader of requests takes as a chunked body.
#[test]
fn a_stream_is_read_back_by_the_reader_of_chunks() {
    let mut rng = Rng(0x5EED_0007);
    let request = match parse(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n", &Limits::default()) {
        Ok(Step::Done { request, .. }) => request,
        other => panic!("{other:?}"),
    };
    for _ in 0..300 {
        let (head, stream) = Response::new(200).stream(&Context::of(&request)).unwrap();
        assert_eq!(read_answer(&head.bytes).1, [("Transfer-Encoding".to_string(), "chunked".to_string())]);
        let mut wire = b"POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        let mut all = Vec::new();
        for _ in 0..rng.below(8) {
            let length = *rng.pick(&[0, 1, 9, 15, 16, 17, 255, 256, 4096, 70_000]);
            let piece = rng.bytes(length);
            wire.extend(stream.chunk(&piece));
            all.extend(piece);
        }
        wire.extend(stream.end());
        let Ok(Step::Done { request, used }) = parse(&wire, &Limits::default()) else { panic!("the chunks were not read") };
        assert_eq!((used, request.body), (wire.len(), all));
    }
}

/// Any frame that is written is read back the same, by the side that it is for.
#[test]
fn a_frame_is_read_back() {
    let mut rng = Rng(0x5EED_0008);
    for _ in 0..3000 {
        let opcode = *rng.pick(&[Opcode::Continuation, Opcode::Text, Opcode::Binary, Opcode::Close, Opcode::Ping, Opcode::Pong]);
        let length = if opcode.is_control() { rng.below(126) } else { *rng.pick(&[0, 1, 125, 126, 127, 500, 65535, 65536, 70_000]) };
        let frame = Frame { fin: opcode.is_control() || rng.below(2) == 0, opcode, payload: rng.bytes(length) };
        let key = (rng.below(2) == 0).then(|| [rng.next() as u8, rng.next() as u8, rng.next() as u8, rng.next() as u8]);
        let mut bytes = write_frame(frame.fin, frame.opcode, &frame.payload, key).unwrap();
        let whole = bytes.len();
        let after = rng.below(5);
        bytes.extend(rng.bytes(after));
        let reader = if key.is_some() { Role::Server } else { Role::Client };
        assert_eq!(parse_frame(&bytes, reader, MAX_MESSAGE), Ok(Some((frame, whole))));
        // The bytes on the wire are not the payload when there is a mask whose key is not zero
        if key.is_some_and(|key| key.iter().all(|b| *b != 0)) && length > 0 {
            assert!(bytes[whole - length..whole] != parse_frame(&bytes, reader, MAX_MESSAGE).unwrap().unwrap().0.payload[..]);
        }
    }
}

/// Messages of any size go from a client to a server and back, in fragments that the test makes itself.
#[test]
fn messages_cross_between_two_connections() {
    let mut rng = Rng(0x5EED_0009);
    let mut client = Connection::new(Role::Client, MAX_MESSAGE);
    let mut server = Connection::new(Role::Server, MAX_MESSAGE);
    let read_all = |connection: &mut Connection, bytes: &[u8], key: [u8; 4]| {
        let (mut rest, mut events, mut sent) = (bytes, Vec::new(), Vec::new());
        loop {
            let outcome = connection.read(rest, key);
            rest = &rest[outcome.used..];
            events.extend(outcome.event);
            sent.extend(outcome.send);
            if outcome.used == 0 || outcome.close {
                assert!(rest.is_empty() || outcome.close);
                return (events, sent);
            }
        }
    };
    for round in 0..400 {
        let key = [rng.next() as u8, rng.next() as u8, rng.next() as u8, rng.next() as u8];
        let length = *rng.pick(&[0, 1, 100, 126, 3000, 66_000]);
        let text: String = (0..length).map(|_| *rng.pick(&['a', 'ñ', '😀', ' ', '\n', '\0'])).collect();
        // The client sends it whole, the server echoes it in fragments cut at any byte, also inside of a character
        let (events, _) = read_all(&mut server, &client.send(Out::Text(&text), key).unwrap(), key);
        assert_eq!(events, [Event::Text(text.clone())], "round {round}");
        let mut echo = Vec::new();
        let bytes = text.as_bytes();
        let mut at = 0;
        loop {
            let end = (at + 1 + rng.below(40_000)).min(bytes.len());
            let opcode = if at == 0 { Opcode::Text } else { Opcode::Continuation };
            echo.extend(write_frame(end == bytes.len(), opcode, &bytes[at..end], None).unwrap());
            if rng.below(3) == 0 && end < bytes.len() {
                echo.extend(server.send(Out::Ping(b"between"), key).unwrap());
            }
            at = end;
            if at == bytes.len() {
                break;
            }
        }
        let (events, pongs) = read_all(&mut client, &echo, key);
        assert_eq!(events.last(), Some(&Event::Text(text)));
        let (answers, _) = read_all(&mut server, &pongs, key);
        assert_eq!(answers.len(), events.len() - 1);
        assert!(answers.iter().all(|event| *event == Event::Pong(b"between".to_vec())));
    }
}
