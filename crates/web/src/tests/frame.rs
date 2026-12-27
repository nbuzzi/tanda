//! Frames of WebSocket: the examples of RFC 6455, every length, and every way to be wrong.
use crate::frame::{parse_frame, write_frame, Fault, Frame, Opcode, Role, MAX_CONTROL};

const BIG: usize = 1 << 20;

/// The answer for these bytes. Every shorter start has to say "more", or the same fault earlier.
pub fn every_way(bytes: &[u8], role: Role, max: usize) -> Result<(Frame, usize), Fault> {
    let whole = parse_frame(bytes, role, max).map(|found| found.expect("the frame is complete"));
    let used = whole.as_ref().map_or(bytes.len(), |(_, used)| *used);
    for cut in 0..used {
        match parse_frame(&bytes[..cut], role, max) {
            Ok(None) => {}
            Err(fault) => assert_eq!(Err(fault), whole, "cut at {cut}"),
            Ok(Some(frame)) => panic!("a frame from {cut} of {used} bytes: {frame:?}"),
        }
    }
    whole
}

fn frame(fin: bool, opcode: Opcode, payload: &[u8]) -> Frame {
    Frame { fin, opcode, payload: payload.to_vec() }
}

/// RFC 6455, 5.7.
#[test]
fn the_examples_of_the_rfc() {
    let hello = [0x48, 0x65, 0x6c, 0x6c, 0x6f];
    // A single-frame unmasked text message
    assert_eq!(every_way(&[0x81, 0x05, 0x48, 0x65, 0x6c, 0x6c, 0x6f], Role::Client, BIG), Ok((frame(true, Opcode::Text, &hello), 7)));
    // A single-frame masked text message
    let masked = [0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58];
    assert_eq!(every_way(&masked, Role::Server, BIG), Ok((frame(true, Opcode::Text, &hello), 11)));
    assert_eq!(write_frame(true, Opcode::Text, &hello, Some([0x37, 0xfa, 0x21, 0x3d])).unwrap(), masked);
    assert_eq!(write_frame(true, Opcode::Text, &hello, None).unwrap(), [0x81, 0x05, 0x48, 0x65, 0x6c, 0x6c, 0x6f]);
    // A fragmented unmasked text message
    assert_eq!(every_way(&[0x01, 0x03, 0x48, 0x65, 0x6c], Role::Client, BIG), Ok((frame(false, Opcode::Text, b"Hel"), 5)));
    assert_eq!(every_way(&[0x80, 0x02, 0x6c, 0x6f], Role::Client, BIG), Ok((frame(true, Opcode::Continuation, b"lo"), 4)));
    // Unmasked Ping request and masked Ping response
    assert_eq!(every_way(&[0x89, 0x05, 0x48, 0x65, 0x6c, 0x6c, 0x6f], Role::Client, BIG), Ok((frame(true, Opcode::Ping, &hello), 7)));
    let pong = [0x8a, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58];
    assert_eq!(every_way(&pong, Role::Server, BIG), Ok((frame(true, Opcode::Pong, &hello), 11)));
    // 256 bytes binary message in a single unmasked frame
    let mut medium = vec![0x82, 0x7E, 0x01, 0x00];
    medium.extend_from_slice(&[7; 256]);
    assert_eq!(parse_frame(&medium, Role::Client, BIG), Ok(Some((frame(true, Opcode::Binary, &[7; 256]), 260))));
    assert_eq!(write_frame(true, Opcode::Binary, &[7; 256], None).unwrap(), medium);
    // 64KiB binary message in a single unmasked frame
    let mut large = vec![0x82, 0x7F, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00];
    large.extend_from_slice(&vec![9; 65536]);
    assert_eq!(parse_frame(&large, Role::Client, BIG), Ok(Some((frame(true, Opcode::Binary, &vec![9; 65536]), 65546))));
    assert_eq!(write_frame(true, Opcode::Binary, &vec![9; 65536], None).unwrap(), large);
}

/// What is written is read back the same, at every edge of the three forms of a length, with and without a mask.
#[test]
fn every_length_goes_there_and_back() {
    for length in [0, 1, 124, 125, 126, 127, 128, 65534, 65535, 65536, 65537, 100_000] {
        let payload: Vec<u8> = (0..length).map(|i| (i * 7 + 3) as u8).collect();
        for (mask, reader) in
            [(None, Role::Client), (Some([1, 2, 3, 4]), Role::Server), (Some([0, 0, 0, 0]), Role::Server), (Some([255; 4]), Role::Server)]
        {
            let bytes = write_frame(true, Opcode::Binary, &payload, mask).unwrap();
            let header = if length < 126 {
                2
            } else if length < 65536 {
                4
            } else {
                10
            } + if mask.is_some() { 4 } else { 0 };
            assert_eq!(bytes.len(), header + length);
            let found = if length < 200 { every_way(&bytes, reader, BIG) } else { parse_frame(&bytes, reader, BIG).map(Option::unwrap) };
            assert_eq!(found, Ok((frame(true, Opcode::Binary, &payload), bytes.len())), "{length} {mask:?}");
            // A frame that is not complete, at the places where the form of the header changes
            for cut in [0, 1, 2, 3, 4, 9, 10, 13, bytes.len() - 1] {
                if cut < bytes.len() {
                    assert_eq!(parse_frame(&bytes[..cut], reader, BIG), Ok(None), "{length} cut {cut}");
                }
            }
        }
    }
}

#[test]
fn bytes_after_a_frame_are_left() {
    let mut two = write_frame(true, Opcode::Text, b"one", None).unwrap();
    let first = two.len();
    two.extend(write_frame(true, Opcode::Text, b"two", None).unwrap());
    assert_eq!(parse_frame(&two, Role::Client, BIG), Ok(Some((frame(true, Opcode::Text, b"one"), first))));
    assert_eq!(parse_frame(&two[first..], Role::Client, BIG), Ok(Some((frame(true, Opcode::Text, b"two"), first))));
    assert_eq!(parse_frame(b"", Role::Server, BIG), Ok(None));
}

/// RFC 6455, 5.1: a client masks, and a server does not.
#[test]
fn the_mask_is_required_from_a_client_and_refused_from_a_server() {
    let plain = write_frame(true, Opcode::Text, b"hi", None).unwrap();
    let masked = write_frame(true, Opcode::Text, b"hi", Some([9, 8, 7, 6])).unwrap();
    assert_eq!(every_way(&plain, Role::Server, BIG), Err(Fault::NotMasked));
    assert_eq!(every_way(&masked, Role::Client, BIG), Err(Fault::Masked));
    assert!(every_way(&plain, Role::Client, BIG).is_ok() && every_way(&masked, Role::Server, BIG).is_ok());
    // Told with two bytes, before any payload
    assert_eq!(parse_frame(&plain[..2], Role::Server, BIG), Err(Fault::NotMasked));
}

/// RFC 6455, 5.2: the bits and numbers that have no meaning here.
#[test]
fn reserved_bits_and_unknown_opcodes() {
    for bit in [0x40, 0x20, 0x10, 0x70] {
        assert_eq!(every_way(&[0x81 | bit, 0x00], Role::Client, BIG), Err(Fault::Reserved));
        // Told with the first byte
        assert_eq!(parse_frame(&[0x81 | bit], Role::Client, BIG), Err(Fault::Reserved));
    }
    for opcode in [3u8, 4, 5, 6, 7, 0xb, 0xc, 0xd, 0xe, 0xf] {
        assert_eq!(every_way(&[0x80 | opcode, 0x00], Role::Client, BIG), Err(Fault::Opcode(opcode)));
    }
    for (number, opcode) in
        [(0, Opcode::Continuation), (1, Opcode::Text), (2, Opcode::Binary), (8, Opcode::Close), (9, Opcode::Ping), (10, Opcode::Pong)]
    {
        assert_eq!(every_way(&[0x80 | number, 0x00], Role::Client, BIG), Ok((frame(true, opcode, b""), 2)));
        assert_eq!(opcode.is_control(), number >= 8);
    }
}

/// RFC 6455, 5.2: a length is written in its shortest form, and its highest bit is 0.
#[test]
fn lengths_in_their_shortest_form() {
    let sixteen = |n: u16| [&[0x82, 126][..], &n.to_be_bytes()].concat();
    let sixty_four = |n: u64| [&[0x82, 127][..], &n.to_be_bytes()].concat();
    assert_eq!(every_way(&sixteen(0), Role::Client, BIG), Err(Fault::Length));
    assert_eq!(every_way(&sixteen(125), Role::Client, BIG), Err(Fault::Length));
    assert_eq!(parse_frame(&sixteen(126), Role::Client, BIG), Ok(None));
    assert_eq!(every_way(&sixty_four(0), Role::Client, BIG), Err(Fault::Length));
    assert_eq!(every_way(&sixty_four(65535), Role::Client, BIG), Err(Fault::Length));
    assert_eq!(parse_frame(&sixty_four(65536), Role::Client, BIG), Ok(None));
    assert_eq!(every_way(&sixty_four(1 << 63), Role::Client, BIG), Err(Fault::Length));
    assert_eq!(every_way(&sixty_four(u64::MAX), Role::Client, BIG), Err(Fault::Length));
    // Too long for the limit is told from the header alone, and nothing is waited for
    assert_eq!(every_way(&sixty_four((1 << 63) - 1), Role::Client, BIG), Err(Fault::TooBig));
    assert_eq!(every_way(&sixty_four(BIG as u64 + 1), Role::Client, BIG), Err(Fault::TooBig));
    assert_eq!(parse_frame(&sixty_four(BIG as u64), Role::Client, BIG), Ok(None));
}

#[test]
fn the_limit_of_a_payload() {
    let bytes = |n: usize| write_frame(true, Opcode::Binary, &vec![1; n], None).unwrap();
    for limit in [0, 1, 125, 126, 300, 65536] {
        assert_eq!(parse_frame(&bytes(limit), Role::Client, limit).map(|f| f.unwrap().1), Ok(bytes(limit).len()));
        assert_eq!(parse_frame(&bytes(limit + 1), Role::Client, limit), Err(Fault::TooBig), "{limit}");
    }
    // Control frames have their own limit, and the limit of data does not touch them
    let ping = write_frame(true, Opcode::Ping, &[1; MAX_CONTROL], None).unwrap();
    assert!(parse_frame(&ping, Role::Client, 0).unwrap().is_some());
}

/// RFC 6455, 5.5: control frames have at most 125 bytes and are never split.
#[test]
fn control_frames_are_short_and_whole() {
    for (number, opcode) in [(8u8, Opcode::Close), (9, Opcode::Ping), (10, Opcode::Pong)] {
        let longest = write_frame(true, opcode, &[b'a'; MAX_CONTROL], None).unwrap();
        assert_eq!(every_way(&longest, Role::Client, BIG).map(|f| f.0.payload.len()), Ok(MAX_CONTROL));
        assert_eq!(write_frame(true, opcode, &[b'a'; MAX_CONTROL + 1], None), Err(Fault::ControlTooLong));
        assert_eq!(write_frame(false, opcode, b"", None), Err(Fault::ControlSplit));
        let mut long = vec![0x80 | number, 126, 0, 126];
        long.extend_from_slice(&[b'a'; 126]);
        assert_eq!(every_way(&long, Role::Client, BIG), Err(Fault::ControlTooLong));
        assert_eq!(every_way(&[0x80 | number, 127, 0, 0, 0, 0, 0, 1, 0, 0], Role::Client, BIG), Err(Fault::ControlTooLong));
        assert_eq!(every_way(&[number, 0x00], Role::Client, BIG), Err(Fault::ControlSplit));
    }
    assert!(write_frame(false, Opcode::Text, b"", None).is_ok() && write_frame(false, Opcode::Continuation, b"x", None).is_ok());
}

/// RFC 6455, 7.4.1: the close code for each fault.
#[test]
fn every_fault_has_its_close_code() {
    for (fault, code) in [
        (Fault::Reserved, 1002),
        (Fault::Opcode(3), 1002),
        (Fault::NotMasked, 1002),
        (Fault::Masked, 1002),
        (Fault::Length, 1002),
        (Fault::ControlTooLong, 1002),
        (Fault::ControlSplit, 1002),
        (Fault::Continuation, 1002),
        (Fault::Interleaved, 1002),
        (Fault::CloseLength, 1002),
        (Fault::CloseCode(1005), 1002),
        (Fault::Utf8, 1007),
        (Fault::TooBig, 1009),
    ] {
        assert_eq!(fault.code(), code, "{fault:?}");
        let text = fault.to_string();
        assert!(!text.is_empty() && text.len() <= 123 && text.is_ascii() && !text.contains('\n'), "{text}");
    }
}
