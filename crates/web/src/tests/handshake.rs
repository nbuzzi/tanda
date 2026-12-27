//! SHA-1 and base64 against the vectors of their RFCs, and the handshake of WebSocket on both sides.
use crate::handshake::{accept, accept_key, client_check, client_request, is_upgrade, offered_protocols, Accepted, HandshakeError};
use crate::hash::{base64_decode, base64_encode, sha1};
use crate::request::{parse, Limits, Request, Step, MAX_HEADER_BYTES};
use crate::response::Context;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

/// RFC 3174, 7.3: the four tests and their results.
#[test]
fn sha1_of_the_rfc() {
    assert_eq!(hex(&sha1(b"abc")), "A9 99 3E 36 47 06 81 6A BA 3E 25 71 78 50 C2 6C 9C D0 D8 9D");
    let second = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    assert_eq!(hex(&sha1(second)), "84 98 3E 44 1C 3B D2 6E BA AE 4A A1 F9 51 29 E5 E5 46 70 F1");
    assert_eq!(hex(&sha1(&vec![b'a'; 1_000_000])), "34 AA 97 3C D4 C4 DA A4 F6 1E EB 2B DB AD 27 31 65 34 01 6F");
    let fourth = "0123456701234567012345670123456701234567012345670123456701234567".repeat(10);
    assert_eq!(hex(&sha1(fourth.as_bytes())), "DE A3 56 A2 CD DD 90 C7 A7 EC ED C5 EB B5 63 93 4F 46 04 52");
}

/// The lengths around the edge of a block: 55, 56, 63, 64 and 65 bytes. These results were made with the SHA-1 of Python.
#[test]
fn sha1_of_nothing_and_at_the_edges() {
    assert_eq!(hex(&sha1(b"")), "DA 39 A3 EE 5E 6B 4B 0D 32 55 BF EF 95 60 18 90 AF D8 07 09");
    assert_eq!(hex(&sha1(&[b'a'; 55])), "C1 C8 BB DC 22 79 6E 28 C0 E1 51 63 D2 08 99 B6 56 21 D6 5A");
    assert_eq!(hex(&sha1(&[b'a'; 56])), "C2 DB 33 0F 60 83 85 4C 99 D4 B5 BF B6 E8 F2 9F 20 1B E6 99");
    assert_eq!(hex(&sha1(&[b'a'; 63])), "03 F0 9F 5B 15 8A 7A 8C DA D9 20 BD DC 29 B8 1C 18 A5 51 F5");
    assert_eq!(hex(&sha1(&[b'a'; 64])), "00 98 BA 82 4B 5C 16 42 7B D7 A1 12 2A 5A 44 2A 25 EC 64 4D");
    assert_eq!(hex(&sha1(&[b'a'; 65])), "11 65 53 26 C7 08 D7 03 19 BE 26 10 E8 A5 7D 9A 5B 95 9D 3B");
}

/// RFC 4648, 10.
#[test]
fn base64_of_the_rfc() {
    for (plain, coded) in
        [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")]
    {
        assert_eq!(base64_encode(plain.as_bytes()), coded);
        assert_eq!(base64_decode(coded), Some(plain.as_bytes().to_vec()));
    }
    let all: Vec<u8> = (0..=255).collect();
    assert_eq!(base64_decode(&base64_encode(&all)), Some(all));
    assert!(base64_encode(&[0xfb, 0xff]).contains(['+', '/']));
}

#[test]
fn base64_that_is_refused() {
    for bad in ["Zg", "Zg=", "Z", "Zg==Zg==", "Zm9v\n", " Zm9v", "Zm9-", "Zm9_", "=Zg=", "Z===", "Zh==", "Zm9=", "Zm8=Zm8=", "====", "Zmé="]
    {
        assert_eq!(base64_decode(bad), None, "{bad:?}");
    }
}

fn request(text: &str) -> Request {
    match parse(text.as_bytes(), &Limits::default()) {
        Ok(Step::Done { request, .. }) => request,
        other => panic!("{other:?}"),
    }
}

/// The request of RFC 6455, 1.2.
const OPENING: &str = "GET /chat HTTP/1.1\r\nHost: server.example.com\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nOrigin: http://example.com\r\nSec-WebSocket-Protocol: chat, superchat\r\n\
Sec-WebSocket-Version: 13\r\n\r\n";

/// RFC 6455, 1.3: the key of the example and its answer.
#[test]
fn the_accept_of_the_rfc() {
    assert_eq!(accept_key("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
}

/// RFC 6455, 1.2: the answer of the example, byte for byte.
#[test]
fn the_server_accepts_the_example() {
    let asked = request(OPENING);
    assert!(is_upgrade(&asked));
    assert_eq!(offered_protocols(&asked), ["chat", "superchat"]);
    let answer = accept(&asked, Some("chat")).unwrap();
    let written = answer.to_bytes(&Context::of(&asked)).unwrap();
    let expected = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\nSec-WebSocket-Protocol: chat\r\n\r\n";
    assert_eq!(String::from_utf8(written.bytes).unwrap(), expected);
    assert!(written.keep_alive);
    assert_eq!(accept(&asked, None).unwrap().header("sec-websocket-protocol"), None);
    assert_eq!(accept(&asked, Some("other")).unwrap_err().status, 400);
}

/// RFC 6455, 4.2.1: each thing that the opening has to have.
#[test]
fn the_server_refuses_what_is_not_an_opening() {
    let status = |change: fn(&str) -> String| {
        let asked = request(&change(OPENING));
        let refusal = accept(&asked, None).unwrap_err();
        assert!(!refusal.reason.is_empty() && !refusal.reason.contains('\n'));
        (refusal.status, refusal.response())
    };
    assert_eq!(status(|o| o.replace("GET", "POST")).0, 400);
    assert_eq!(status(|o| o.replace("HTTP/1.1", "HTTP/1.0")).0, 400);
    assert_eq!(status(|o| o.replace("Upgrade: websocket\r\n", "")).0, 400);
    assert_eq!(status(|o| o.replace("Upgrade: websocket\r\n", "Upgrade: h2c\r\n")).0, 400);
    assert_eq!(status(|o| o.replace("Connection: Upgrade\r\n", "")).0, 400);
    assert_eq!(status(|o| o.replace("Connection: Upgrade\r\n", "Connection: keep-alive\r\n")).0, 400);
    assert_eq!(status(|o| o.replace("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n", "")).0, 400);
    assert_eq!(status(|o| o.replace("dGhlIHNhbXBsZSBub25jZQ==", "dGhlIHNhbXBsZSBub25jZQ")).0, 400);
    assert_eq!(status(|o| o.replace("dGhlIHNhbXBsZSBub25jZQ==", "Zm9vYmFy")).0, 400);
    assert_eq!(status(|o| o.replace("Origin:", "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nOrigin:")).0, 400);
    // 4.4: another version is answered with the one that is spoken here
    for change in [(|o| o.replace("Version: 13", "Version: 8")) as fn(&str) -> String, |o| o.replace("Sec-WebSocket-Version: 13\r\n", "")] {
        let (code, answer) = status(change);
        assert_eq!((code, answer.header("sec-websocket-version"), answer.header("upgrade")), (426, Some("13"), Some("websocket")));
    }
    // Case does not count in the two lists (RFC 6455, 4.2.1)
    let relaxed =
        OPENING.replace("Upgrade: websocket", "Upgrade: WebSocket").replace("Connection: Upgrade", "Connection: keep-alive, upgrade");
    assert!(accept(&request(&relaxed), None).is_ok());
    assert!(!is_upgrade(&request("GET / HTTP/1.1\r\nHost: a\r\n\r\n")));
    assert!(offered_protocols(&request("GET / HTTP/1.1\r\nHost: a\r\n\r\n")).is_empty());
}

const KEY: [u8; 16] = *b"the sample nonce";

/// The client writes what the server of this crate reads, and reads what it answers.
#[test]
fn a_client_and_a_server_agree() {
    let opening = client_request("server.example.com", "/chat?room=1", KEY, &["chat", "superchat"]).unwrap();
    let text = String::from_utf8(opening.clone()).unwrap();
    assert!(text.starts_with("GET /chat?room=1 HTTP/1.1\r\nHost: server.example.com\r\n"));
    assert!(
        text.contains("\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n")
            && text.contains("\r\nSec-WebSocket-Protocol: chat, superchat\r\n")
    );
    let asked = request(&text);
    let mut answer = accept(&asked, Some("superchat")).unwrap().to_bytes(&Context::of(&asked)).unwrap().bytes;
    let whole = answer.len();
    answer.extend_from_slice(&[0x81, 0x00]);
    assert_eq!(
        client_check(&answer, KEY, &["chat", "superchat"]),
        Ok(Some(Accepted { used: whole, protocol: Some("superchat".to_string()) }))
    );
    for cut in 0..whole {
        assert_eq!(client_check(&answer[..cut], KEY, &["chat", "superchat"]), Ok(None), "cut at {cut}");
    }
    let plain = client_request("a", "/", KEY, &[]).unwrap();
    assert!(!String::from_utf8(plain).unwrap().contains("Protocol"));
}

#[test]
fn the_client_refuses_bad_input_of_its_own() {
    for (host, target, protocols) in [
        ("", "/", vec![]),
        ("a b", "/", vec![]),
        ("a\r\nX: 1", "/", vec![]),
        ("a/b", "/", vec![]),
        ("a", "", vec![]),
        ("a", "chat", vec![]),
        ("a", "/a b", vec![]),
        ("a", "/a\r\nX: 1", vec![]),
        ("a", "/a#b", vec![]),
        ("a", "/ñ", vec![]),
        ("a", "/", vec!["a b"]),
        ("a", "/", vec![""]),
        ("a", "/", vec!["a", "a"]),
    ] {
        assert!(
            matches!(client_request(host, target, KEY, &protocols), Err(HandshakeError::Input(_))),
            "{host:?} {target:?} {protocols:?}"
        );
    }
}

/// RFC 6455, 4.1: what the client has to check in the answer.
#[test]
fn the_client_checks_the_answer() {
    let good = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n";
    let check = |text: &str| client_check(text.as_bytes(), KEY, &["chat"]);
    assert_eq!(check(good), Ok(Some(Accepted { used: good.len(), protocol: None })));
    assert_eq!(check(&good.replace("101 Switching Protocols", "200 OK")), Err(HandshakeError::Status(200)));
    assert_eq!(check(&good.replace("101 Switching Protocols", "404 Not Found")), Err(HandshakeError::Status(404)));
    assert_eq!(check(&good.replace("xOo=", "xOo=x")), Err(HandshakeError::Accept));
    assert_eq!(check(&good.replace("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n", "")), Err(HandshakeError::Accept));
    assert_eq!(check(&good.replace("s3pP", "S3pP")), Err(HandshakeError::Accept));
    assert_eq!(check(&good.replace("Upgrade: websocket\r\n", "")), Err(HandshakeError::NotUpgraded));
    assert_eq!(check(&good.replace("Connection: Upgrade\r\n", "")), Err(HandshakeError::NotUpgraded));
    assert_eq!(check(&good.replace("\r\n\r\n", "\r\nSec-WebSocket-Protocol: other\r\n\r\n")), Err(HandshakeError::Protocol));
    assert_eq!(
        check(&good.replace("\r\n\r\n", "\r\nSec-WebSocket-Extensions: permessage-deflate\r\n\r\n")),
        Err(HandshakeError::Extension)
    );
    let chosen = check(&good.replace("\r\n\r\n", "\r\nSec-WebSocket-Protocol: chat\r\n\r\n")).unwrap().unwrap();
    assert_eq!(chosen.protocol.as_deref(), Some("chat"));
    for bad in [
        "HTTP/1.1 101\r\n\r\n",
        "HTTP/2 101 x\r\n\r\n",
        "101 x\r\n\r\n",
        "HTTP/1.1 1o1 x\r\n\r\n",
        "HTTP/1.1 101 x\r\nBad : 1\r\n\r\n",
        "HTTP/1.1 101 x\nA: 1\r\n\r\n",
        "\r\n\r\n",
    ] {
        assert!(
            matches!(check(bad), Err(HandshakeError::Malformed(_)) | Err(HandshakeError::NotUpgraded) | Err(HandshakeError::Accept)),
            "{bad:?}"
        );
    }
    assert!(matches!(check("HTTP/2 101 x\r\n\r\n"), Err(HandshakeError::Malformed(_))));
    assert!(matches!(check("HTTP/1.1 101 x\nA: 1\r\n\r\n"), Err(HandshakeError::Malformed(_))));
    // An answer that never ends is refused at the limit
    let endless = format!("HTTP/1.1 101 x\r\n{}", "A: 1\r\n".repeat(20_000));
    assert_eq!(check(&endless), Err(HandshakeError::TooLong));
    // The limit and one more
    let nearly = format!("HTTP/1.1 101 x\r\nA: {}", "a".repeat(MAX_HEADER_BYTES - 19));
    assert_eq!((nearly.len(), check(&nearly)), (MAX_HEADER_BYTES, Ok(None)));
    assert_eq!(check(&format!("{nearly}a")), Err(HandshakeError::TooLong));
    let errors = [
        HandshakeError::Input("x".into()),
        HandshakeError::TooLong,
        HandshakeError::Malformed("x".into()),
        HandshakeError::Status(200),
        HandshakeError::NotUpgraded,
        HandshakeError::Accept,
        HandshakeError::Protocol,
        HandshakeError::Extension,
    ];
    for error in errors {
        assert!(!error.to_string().is_empty() && !error.to_string().contains('\n'));
    }
}
