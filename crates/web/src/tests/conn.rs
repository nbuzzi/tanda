//! One connection of WebSocket: messages from fragments, what is sent back, and the close code for each fault.
use crate::conn::{Connection, Event, Out, Outcome, SendError, NO_KEY};
use crate::frame::{close_code_is_valid, parse_frame, write_frame, Fault, Opcode, Role, MAX_CONTROL, MAX_MESSAGE};

const KEY: [u8; 4] = [0x37, 0xfa, 0x21, 0x3d];

/// What a caller sees: the events, the bytes to send back, and whether the connection is to be closed.
type Seen = (Vec<Event>, Vec<u8>, bool);

/// The loop that a caller writes around `read`, with the bytes coming in these pieces.
fn drive(connection: &mut Connection, parts: &[&[u8]]) -> Seen {
    let (mut buffer, mut events, mut sent) = (Vec::new(), Vec::new(), Vec::new());
    for part in parts {
        buffer.extend_from_slice(part);
        loop {
            let Outcome { used, event, send, close } = connection.read(&buffer, KEY);
            assert!(used <= buffer.len());
            buffer.drain(..used);
            sent.extend(send);
            events.extend(event);
            if close {
                assert!(connection.is_closed());
                return (events, sent, true);
            }
            if used == 0 {
                break;
            }
        }
    }
    (events, sent, false)
}

/// What a new connection sees for these bytes. Whole, cut in two at every place, and byte by byte have to agree.
fn every_way(role: Role, max: usize, bytes: &[u8]) -> Seen {
    let whole = drive(&mut Connection::new(role, max), &[bytes]);
    for cut in 0..=bytes.len() {
        assert_eq!(drive(&mut Connection::new(role, max), &[&bytes[..cut], &bytes[cut..]]), whole, "cut at {cut}");
    }
    let single: Vec<&[u8]> = bytes.chunks(1).collect();
    assert_eq!(drive(&mut Connection::new(role, max), &single), whole, "byte by byte");
    whole
}

/// What a server sees for frames of a client.
fn server(bytes: &[u8]) -> Seen {
    every_way(Role::Server, MAX_MESSAGE, bytes)
}

/// A frame as a client sends it.
fn masked(fin: bool, opcode: Opcode, payload: &[u8]) -> Vec<u8> {
    write_frame(fin, opcode, payload, Some(KEY)).unwrap()
}

fn plain(fin: bool, opcode: Opcode, payload: &[u8]) -> Vec<u8> {
    write_frame(fin, opcode, payload, None).unwrap()
}

fn close_payload(code: u16, reason: &str) -> Vec<u8> {
    [&code.to_be_bytes()[..], reason.as_bytes()].concat()
}

/// The fault that ends the connection: it is the last event, a close frame with its code is sent, and the connection closes.
fn fault(bytes: &[u8]) -> Fault {
    fault_with(MAX_MESSAGE, bytes)
}

fn fault_with(max: usize, bytes: &[u8]) -> Fault {
    let (events, sent, close) = every_way(Role::Server, max, bytes);
    let Some(Event::Fault(fault)) = events.last() else { panic!("no fault: {events:?}") };
    let (frame, used) = parse_frame(&sent, Role::Client, MAX_MESSAGE).unwrap().unwrap();
    assert_eq!((used, frame.opcode, &frame.payload[..2]), (sent.len(), Opcode::Close, &fault.code().to_be_bytes()[..]));
    assert_eq!(std::str::from_utf8(&frame.payload[2..]).unwrap(), fault.to_string());
    assert!(close);
    *fault
}

#[test]
fn messages_come_whole() {
    assert_eq!(server(&masked(true, Opcode::Text, "hola ñ".as_bytes())), (vec![Event::Text("hola ñ".to_string())], vec![], false));
    assert_eq!(server(&masked(true, Opcode::Binary, &[0, 255, 7])), (vec![Event::Binary(vec![0, 255, 7])], vec![], false));
    assert_eq!(server(&masked(true, Opcode::Text, b"")), (vec![Event::Text(String::new())], vec![], false));
    let two = [masked(true, Opcode::Text, b"a"), masked(true, Opcode::Binary, b"b")].concat();
    assert_eq!(server(&two).0, [Event::Text("a".to_string()), Event::Binary(b"b".to_vec())]);
    assert_eq!(server(b""), (vec![], vec![], false));
}

/// RFC 6455, 5.4, with the fragments of the example of 5.7.
#[test]
fn fragments_become_one_message() {
    let hello = [masked(false, Opcode::Text, b"Hel"), masked(true, Opcode::Continuation, b"lo")].concat();
    assert_eq!(server(&hello), (vec![Event::Text("Hello".to_string())], vec![], false));
    let parts = [
        masked(false, Opcode::Binary, b"a"),
        masked(false, Opcode::Continuation, b""),
        masked(false, Opcode::Continuation, b"bc"),
        masked(true, Opcode::Continuation, b""),
    ];
    assert_eq!(server(&parts.concat()).0, [Event::Binary(b"abc".to_vec())]);
    // A control frame may come between the fragments, and is handled at once
    let between =
        [masked(false, Opcode::Text, b"Hel"), masked(true, Opcode::Ping, b"?"), masked(true, Opcode::Continuation, b"lo")].concat();
    let (events, sent, _) = server(&between);
    assert_eq!(events, [Event::Ping(b"?".to_vec()), Event::Text("Hello".to_string())]);
    assert_eq!(sent, plain(true, Opcode::Pong, b"?"));
}

/// RFC 6455, 5.5.2 and 5.5.3: a pong with the same bytes answers a ping. A pong is answered with nothing.
#[test]
fn a_ping_is_answered_with_a_pong() {
    let (events, sent, close) = server(&masked(true, Opcode::Ping, b"Hello"));
    assert_eq!((events, sent, close), (vec![Event::Ping(b"Hello".to_vec())], vec![0x8a, 0x05, 0x48, 0x65, 0x6c, 0x6c, 0x6f], false));
    assert_eq!(server(&masked(true, Opcode::Pong, b"x")), (vec![Event::Pong(b"x".to_vec())], vec![], false));
    let longest = [7; MAX_CONTROL];
    assert_eq!(server(&masked(true, Opcode::Ping, &longest)).1, plain(true, Opcode::Pong, &longest));
}

/// RFC 6455, 5.5.1 and 7.1.2: a close is answered with a close that has the same code, and then the connection ends.
#[test]
fn the_other_side_closes() {
    let bytes = [masked(true, Opcode::Close, &close_payload(1000, "adiós")), masked(true, Opcode::Text, b"late")].concat();
    let (events, sent, close) = server(&bytes);
    assert_eq!(events, [Event::Close { code: Some(1000), reason: "adiós".to_string() }]);
    assert_eq!((sent, close), (plain(true, Opcode::Close, &1000u16.to_be_bytes()), true));
    // Without a code, the answer has none either
    let (events, sent, close) = server(&masked(true, Opcode::Close, b""));
    assert_eq!((events, sent, close), (vec![Event::Close { code: None, reason: String::new() }], vec![0x88, 0x00], true));
    for code in [1000, 1001, 1002, 1003, 1007, 1008, 1009, 1010, 1011, 1012, 1013, 1014, 3000, 4999] {
        assert!(close_code_is_valid(code));
        assert_eq!(
            server(&masked(true, Opcode::Close, &close_payload(code, ""))).0,
            [Event::Close { code: Some(code), reason: String::new() }]
        );
    }
}

#[test]
fn after_the_end_nothing_is_read_or_sent() {
    let mut connection = Connection::new(Role::Server, MAX_MESSAGE);
    assert!(!connection.is_closed());
    drive(&mut connection, &[&masked(true, Opcode::Close, b"")]);
    assert!(connection.is_closed());
    let again = connection.read(&masked(true, Opcode::Text, b"x"), NO_KEY);
    assert_eq!(again, Outcome { used: 0, event: None, send: vec![], close: true });
    assert_eq!(connection.send(Out::Text("x"), NO_KEY), Err(SendError::Closed));
    assert_eq!(connection.send(Out::Close(None, ""), NO_KEY), Err(SendError::Closed));
}

/// RFC 6455, 7.1.2, when this side begins.
#[test]
fn this_side_closes() {
    let mut connection = Connection::new(Role::Server, MAX_MESSAGE);
    let sent = connection.send(Out::Close(Some(1001), "going away"), NO_KEY).unwrap();
    assert_eq!(sent, plain(true, Opcode::Close, &close_payload(1001, "going away")));
    assert!(!connection.is_closed());
    // No more messages go out, and a second close neither (RFC 6455, 5.5.1)
    assert_eq!(connection.send(Out::Binary(b"x"), NO_KEY), Err(SendError::Closed));
    assert_eq!(connection.send(Out::Close(Some(1000), ""), NO_KEY), Err(SendError::Closed));
    // What the other side still sends is read, a ping gets no pong anymore, and its close ends it without an answer
    let rest =
        [masked(true, Opcode::Text, b"last"), masked(true, Opcode::Ping, b""), masked(true, Opcode::Close, &close_payload(1001, ""))]
            .concat();
    let (events, sent, close) = drive(&mut connection, &[&rest]);
    assert_eq!(events, [Event::Text("last".to_string()), Event::Ping(vec![]), Event::Close { code: Some(1001), reason: String::new() }]);
    assert_eq!((sent, close), (vec![], true));
    // A fault after this side closed: the connection ends, and no second close is sent
    let mut connection = Connection::new(Role::Server, MAX_MESSAGE);
    connection.send(Out::Close(None, ""), NO_KEY).unwrap();
    let (events, sent, close) = drive(&mut connection, &[&[0xff, 0xff]]);
    assert_eq!((events, sent, close), (vec![Event::Fault(Fault::Reserved)], vec![], true));
}

#[test]
fn what_is_sent() {
    let mut connection = Connection::new(Role::Server, MAX_MESSAGE);
    assert_eq!(connection.send(Out::Text("hé"), NO_KEY).unwrap(), plain(true, Opcode::Text, "hé".as_bytes()));
    assert_eq!(connection.send(Out::Binary(&[1, 2]), KEY).unwrap(), plain(true, Opcode::Binary, &[1, 2]));
    assert_eq!(connection.send(Out::Ping(b"p"), NO_KEY).unwrap(), plain(true, Opcode::Ping, b"p"));
    assert_eq!(connection.send(Out::Pong(b"q"), NO_KEY).unwrap(), plain(true, Opcode::Pong, b"q"));
    assert_eq!(connection.send(Out::Ping(&[0; MAX_CONTROL + 1]), NO_KEY), Err(SendError::ControlTooLong));
    assert_eq!(connection.send(Out::Pong(&[0; MAX_CONTROL + 1]), NO_KEY), Err(SendError::ControlTooLong));
    // What is refused changes nothing: the connection is still open
    for code in [0, 999, 1004, 1005, 1006, 1015, 1016, 2999, 5000, 65535] {
        assert!(!close_code_is_valid(code));
        assert_eq!(connection.send(Out::Close(Some(code), ""), NO_KEY), Err(SendError::CloseCode(code)));
    }
    assert_eq!(connection.send(Out::Close(None, "why"), NO_KEY), Err(SendError::ReasonWithoutCode));
    assert_eq!(connection.send(Out::Close(Some(1000), &"r".repeat(124)), NO_KEY), Err(SendError::ControlTooLong));
    assert!(connection.send(Out::Close(Some(1000), &"r".repeat(123)), NO_KEY).is_ok());
    for error in [SendError::Closed, SendError::ControlTooLong, SendError::CloseCode(5), SendError::ReasonWithoutCode] {
        assert!(!error.to_string().is_empty() && !error.to_string().contains('\n'));
    }
}

/// A client masks what it sends, also the pong and the close that `read` makes, with the key of the caller.
#[test]
fn a_client_masks_everything() {
    let bytes =
        [plain(true, Opcode::Text, b"hi"), plain(true, Opcode::Ping, b"p"), plain(true, Opcode::Close, &close_payload(1000, ""))].concat();
    let (events, sent, close) = every_way(Role::Client, MAX_MESSAGE, &bytes);
    assert_eq!(events.len(), 3);
    assert_eq!(sent, [masked(true, Opcode::Pong, b"p"), masked(true, Opcode::Close, &1000u16.to_be_bytes())].concat());
    assert!(close);
    let mut connection = Connection::new(Role::Client, MAX_MESSAGE);
    assert_eq!(connection.send(Out::Text("Hello"), KEY).unwrap(), [0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58]);
    // And a client refuses a frame with a mask
    let (events, sent, _) = every_way(Role::Client, MAX_MESSAGE, &masked(true, Opcode::Text, b"x"));
    assert_eq!(events, [Event::Fault(Fault::Masked)]);
    assert_eq!(parse_frame(&sent, Role::Server, 200).unwrap().unwrap().0.payload[..2], 1002u16.to_be_bytes());
}

/// RFC 6455, 5.4 and 5.1.
#[test]
fn faults_of_the_protocol_close_with_1002() {
    assert_eq!(fault(&masked(true, Opcode::Continuation, b"x")), Fault::Continuation);
    assert_eq!(fault(&masked(false, Opcode::Continuation, b"x")), Fault::Continuation);
    assert_eq!(fault(&[masked(false, Opcode::Text, b"a"), masked(true, Opcode::Text, b"b")].concat()), Fault::Interleaved);
    assert_eq!(fault(&[masked(false, Opcode::Binary, b"a"), masked(false, Opcode::Binary, b"b")].concat()), Fault::Interleaved);
    assert_eq!(fault(&plain(true, Opcode::Text, b"x")), Fault::NotMasked);
    assert_eq!(fault(&[0xc1, 0x80, 1, 2, 3, 4]), Fault::Reserved);
    assert_eq!(fault(&[0x83, 0x80, 1, 2, 3, 4]), Fault::Opcode(3));
    assert_eq!(fault(&[0x09, 0x80, 1, 2, 3, 4]), Fault::ControlSplit);
    assert_eq!(fault(&[0x89, 0xfe, 0, 126]), Fault::ControlTooLong);
    assert_eq!(fault(&[0x82, 0xfe, 0, 5]), Fault::Length);
    // What came before the fault is still told
    let (events, _, _) = server(&[masked(true, Opcode::Text, b"ok"), masked(true, Opcode::Continuation, b"x")].concat());
    assert_eq!(events, [Event::Text("ok".to_string()), Event::Fault(Fault::Continuation)]);
}

/// RFC 6455, 7.4: which close frames may come.
#[test]
fn bad_close_frames() {
    assert_eq!(fault(&masked(true, Opcode::Close, &[0x03])), Fault::CloseLength);
    for code in [0, 999, 1004, 1005, 1006, 1015, 1016, 1100, 2000, 2999, 5000, 65535] {
        assert_eq!(fault(&masked(true, Opcode::Close, &close_payload(code, ""))), Fault::CloseCode(code));
    }
    assert_eq!(fault(&masked(true, Opcode::Close, &[0x03, 0xe8, 0xff])), Fault::Utf8);
    assert_eq!(fault(&masked(true, Opcode::Close, &[0x03, 0xe8, 0xc3])), Fault::Utf8);
}

/// RFC 6455, 5.6 and 8.1: text is UTF-8, as a whole message and not frame by frame.
#[test]
fn text_is_checked_as_utf8_also_across_fragments() {
    let enie = "ñ".as_bytes();
    let split = [masked(false, Opcode::Text, &enie[..1]), masked(true, Opcode::Continuation, &enie[1..])].concat();
    assert_eq!(server(&split).0, [Event::Text("ñ".to_string())]);
    let emoji = "a😀b".as_bytes();
    let frames: Vec<Vec<u8>> = emoji
        .iter()
        .enumerate()
        .map(|(i, b)| masked(i + 1 == emoji.len(), if i == 0 { Opcode::Text } else { Opcode::Continuation }, &[*b]))
        .collect();
    assert_eq!(server(&frames.concat()).0, [Event::Text("a😀b".to_string())]);
    assert_eq!(fault(&masked(true, Opcode::Text, &[0xff])), Fault::Utf8);
    assert_eq!(fault(&masked(true, Opcode::Text, &[b'a', 0xc3])), Fault::Utf8);
    // Half a character at the end of the message
    assert_eq!(fault(&[masked(false, Opcode::Text, b"a"), masked(true, Opcode::Continuation, &enie[..1])].concat()), Fault::Utf8);
    // Two halves that do not fit
    assert_eq!(fault(&[masked(false, Opcode::Text, &enie[..1]), masked(true, Opcode::Continuation, b"(")].concat()), Fault::Utf8);
    // Told as soon as it is sure, before the message ends
    let mut connection = Connection::new(Role::Server, MAX_MESSAGE);
    let early = [masked(false, Opcode::Text, &enie[..1]), masked(false, Opcode::Continuation, b"(")].concat();
    assert_eq!(drive(&mut connection, &[&early]).0, [Event::Fault(Fault::Utf8)]);
    // Binary is not checked
    assert_eq!(server(&masked(true, Opcode::Binary, &[0xff])).0, [Event::Binary(vec![0xff])]);
}

/// The limit and one more, in one frame and in fragments. Too big closes with 1009.
#[test]
fn the_limit_of_a_message() {
    let one = |n: usize| masked(true, Opcode::Binary, &vec![1; n]);
    assert_eq!(every_way(Role::Server, 10, &one(10)).0, [Event::Binary(vec![1; 10])]);
    assert_eq!(fault_with(10, &one(11)), Fault::TooBig);
    let parts = |sizes: &[usize]| -> Vec<u8> {
        let last = sizes.len() - 1;
        let frame = |(i, n): (usize, &usize)| masked(i == last, if i == 0 { Opcode::Text } else { Opcode::Continuation }, &vec![b'a'; *n]);
        sizes.iter().enumerate().flat_map(frame).collect()
    };
    assert_eq!(every_way(Role::Server, 10, &parts(&[4, 0, 6])).0, [Event::Text("a".repeat(10))]);
    assert_eq!(fault_with(10, &parts(&[4, 0, 7])), Fault::TooBig);
    assert_eq!(fault_with(10, &parts(&[10, 1])), Fault::TooBig);
    assert_eq!(fault_with(0, &parts(&[1])), Fault::TooBig);
    assert_eq!(every_way(Role::Server, 0, &parts(&[0, 0])).0, [Event::Text(String::new())]);
    // Told from the header, without the bytes of the frame
    let mut connection = Connection::new(Role::Server, 10);
    assert_eq!(connection.read(&one(11)[..6], NO_KEY).event, Some(Event::Fault(Fault::TooBig)));
    // After a message, the next one has the whole limit again
    let two = [parts(&[5, 5]), one(10)].concat();
    assert_eq!(every_way(Role::Server, 10, &two).0.len(), 2);
    // Control frames do not count
    let with_ping =
        [masked(false, Opcode::Text, &[b'a'; 10]), masked(true, Opcode::Ping, &[0; 100]), masked(true, Opcode::Continuation, b"")].concat();
    assert_eq!(every_way(Role::Server, 10, &with_ping).0.len(), 2);
}

/// A frame written by one side is a message for the other.
#[test]
fn two_connections_talk() {
    let mut client = Connection::new(Role::Client, MAX_MESSAGE);
    let mut server = Connection::new(Role::Server, MAX_MESSAGE);
    let to_server = client.send(Out::Text("¿hola?"), KEY).unwrap();
    assert_eq!(drive(&mut server, &[&to_server]).0, [Event::Text("¿hola?".to_string())]);
    let to_client = server.send(Out::Binary(&[1, 2, 3]), NO_KEY).unwrap();
    assert_eq!(drive(&mut client, &[&to_client]).0, [Event::Binary(vec![1, 2, 3])]);
    let ping = server.send(Out::Ping(b"t"), NO_KEY).unwrap();
    let (_, pong, _) = drive(&mut client, &[&ping]);
    assert_eq!(drive(&mut server, &[&pong]).0, [Event::Pong(b"t".to_vec())]);
    // The closing handshake, begun by the client
    let closing = client.send(Out::Close(Some(1000), "done"), KEY).unwrap();
    let (events, reply, close) = drive(&mut server, &[&closing]);
    assert_eq!((events, close), (vec![Event::Close { code: Some(1000), reason: "done".to_string() }], true));
    let (events, nothing, close) = drive(&mut client, &[&reply]);
    assert_eq!((events, nothing, close), (vec![Event::Close { code: Some(1000), reason: String::new() }], vec![], true));
    assert!(client.is_closed() && server.is_closed());
}
