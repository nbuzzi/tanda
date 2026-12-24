//! A small server at the other end of the socket. It reads what the crate sends as the protocol of PulseAudio says, and answers.
use crate::mixer::Frame;
use crate::output::Device;
use crate::pulse::{parse, Address, Client};
use crate::Error;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::thread::JoinHandle;

const NONE: u32 = u32::MAX;

fn message(fields: &[u32]) -> Vec<u8> {
    let body: Vec<u8> = fields.iter().flat_map(|v| [&b"L"[..], &v.to_be_bytes()].concat()).collect();
    packet(NONE, &body)
}

fn packet(channel: u32, body: &[u8]) -> Vec<u8> {
    let head = [body.len() as u32, channel, 0, 0, 0].iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
    [&head, body].concat()
}

/// The next message: what it belongs to, and what is in it
fn next(stream: &mut UnixStream) -> Option<(u32, Vec<u8>)> {
    let mut head = [0; 20];
    stream.read_exact(&mut head).ok()?;
    let [size, channel, high, low, flags] = std::array::from_fn(|i| u32::from_be_bytes(*head.as_chunks().0.get(i).unwrap()));
    assert_eq!([high, low, flags], [0; 3]);
    let mut body = vec![0; size as usize];
    stream.read_exact(&mut body).ok()?;
    Some((channel, body))
}

fn field(body: &[u8], at: usize) -> u32 {
    assert_eq!(body[at], b'L');
    u32::from_be_bytes(*body[at + 1..].first_chunk().unwrap())
}

/// Lets a client in, and gives it a stream with the number 7. Then `then` goes on.
fn serve<T: Send + 'static>(then: impl FnOnce(UnixStream, Vec<Vec<u8>>) -> T + Send + 'static) -> (Result<Client, Error>, JoinHandle<T>) {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let server = std::thread::spawn(move || {
        let mut asked = vec![];
        for (command, answer) in [(8, vec![0x8000_0000 | 35]), (9, vec![3]), (3, vec![7, 1, 1600])] {
            let (channel, body) = next(&mut theirs).unwrap();
            assert_eq!((channel, field(&body, 0)), (NONE, command));
            // Something that nobody asked for comes first, and the answer comes in pieces.
            let reply = [message(&[99, NONE, 5]), message(&[&[2, field(&body, 5)], &answer[..]].concat())].concat();
            reply.chunks(7).for_each(|part| theirs.write_all(part).unwrap());
            asked.push(body);
        }
        then(theirs, asked)
    });
    (Client::start(Box::new(ours), &[42; 256]), server)
}

fn room(client: &mut Client) -> usize {
    std::iter::repeat_with(|| client.room().unwrap()).find(|room| *room > 0).unwrap()
}

#[test]
fn what_is_asked_for() {
    let (client, server) = serve(|_, asked| asked);
    client.unwrap();
    let asked = server.join().unwrap();
    // The version, and what shows who we are
    assert_eq!((field(&asked[0], 10), asked[0][15], asked[0].len()), (14, b'x', 20 + 256));
    assert_eq!(asked[0][16..20], 256u32.to_be_bytes());
    let name = [&b"Pt"[..], b"application.name\0L\0\0\0\x06x\0\0\0\x06Tanda\0N"].concat();
    assert_eq!(asked[1][10..], name);
    // Float, two channels, 48,000; front left and right; no device by number or name
    let long = |v: u32| [&b"L"[..], &v.to_be_bytes()].concat();
    let expected = [
        &b"a\x05\x02\0\0\xBB\x80m\x02\x01\x02"[..],
        &long(NONE),
        b"N",
        &long(NONE),
        b"0",
        // 40 ms and 10 ms
        &long(15_360),
        &long(NONE),
        &long(3840),
        &long(0),
        b"v\x02\0\x01\0\0\0\x01\0\0",
        b"0000000",
        b"01",
        b"Ptmedia.name\0L\0\0\0\x06x\0\0\0\x06Tanda\0tmedia.role\0L\0\0\0\x05x\0\0\0\x05game\0N",
        b"00",
    ];
    assert_eq!(asked[2][10..], expected.concat());
}

#[test]
fn samples_go_out_as_the_server_wants_them() {
    let (client, server) = serve(|mut stream, _| {
        let first = next(&mut stream).unwrap();
        stream.write_all(&message(&[61, NONE, 7, 16])).unwrap();
        let second = next(&mut stream).unwrap();
        // For another stream, and two that count
        stream.write_all(&[message(&[63, NONE, 8]), message(&[63, NONE, 7]), message(&[61, NONE, 7, 8])].concat()).unwrap();
        let drain = next(&mut stream).unwrap();
        stream.write_all(&message(&[2, field(&drain.1, 5)])).unwrap();
        (first, second, drain.1)
    });
    let mut client = client.unwrap();
    assert_eq!(room(&mut client), 200);
    client.write(&[[0.5, -1.0]; 200]).unwrap();
    assert_eq!(room(&mut client), 2);
    client.write(&[[0.25, 0.0]; 2]).unwrap();
    assert_eq!((room(&mut client), client.gaps(), client.gaps()), (1, 1, 0));
    client.finish();
    let (first, second, drain) = server.join().unwrap();
    let bytes = |f: Frame| f.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>();
    assert_eq!(first, (7, bytes([0.5, -1.0]).repeat(200)));
    assert_eq!(second, (7, bytes([0.25, 0.0]).repeat(2)));
    assert_eq!((field(&drain, 0), field(&drain, 10)), (12, 7));
}

#[test]
fn a_server_that_goes_away_or_ends_the_sound() {
    let (client, server) = serve(|stream, _| drop(stream));
    let mut client = client.unwrap();
    server.join().unwrap();
    client.wanted_nothing();
    let error = std::iter::repeat_with(|| client.room()).find_map(Result::err).unwrap();
    assert_eq!(error, Error::Lost("the connection to the server for sound is lost: it was closed".into()));

    let (client, server) = serve(|mut stream, _| {
        stream.write_all(&message(&[64, NONE, 7])).unwrap();
        stream
    });
    let mut client = client.unwrap();
    client.wanted_nothing();
    let error = std::iter::repeat_with(|| client.room()).find_map(Result::err).unwrap();
    assert_eq!(error, Error::Lost("the connection to the server for sound is lost: it ended the sound".into()));
    drop(server);
}

fn refused(answers: Vec<Vec<u8>>) -> String {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let server = std::thread::spawn(move || {
        for answer in answers {
            next(&mut theirs);
            let _ = theirs.write_all(&answer);
        }
    });
    let error = Client::start(Box::new(ours), &[0; 256]).err().unwrap().to_string();
    server.join().unwrap();
    error
}

#[test]
fn what_a_server_may_say_instead() {
    let lost = "the connection to the server for sound is lost: ";
    assert_eq!(refused(vec![message(&[0, 1, 1])]), "the server for sound does not let this program in: error 1");
    assert_eq!(refused(vec![message(&[2, 1, 13])]), "the server for sound is too old: it speaks version 13, and 14 is needed");
    let start = [message(&[2, 1, 35]), message(&[2, 2, 0])];
    assert_eq!(refused([&start[..], &[message(&[0, 3, 5])]].concat()), "this computer has no device for sound");
    assert_eq!(refused([&start[..], &[message(&[0, 3, 3])]].concat()), "the server for sound refuses to play: error 3");
    assert_eq!(refused(vec![message(&[2])]), format!("{lost}it sent a message that makes no sense"));
    assert_eq!(refused(vec![packet(NONE, b"")]), format!("{lost}it sent a message that makes no sense"));
    assert_eq!(refused(vec![vec![255; 100]]), format!("{lost}it sent a message that is too long"));
    // HTTP, for example
    assert_eq!(refused(vec![b"HTTP/1.1 400 Bad Request\r\n\r\n".to_vec()]), format!("{lost}it sent a message that is too long"));
}

#[test]
fn a_server_that_wants_too_much_gets_a_second_at_most() {
    let (client, server) = serve(|mut stream, _| {
        for _ in 0..200 {
            stream.write_all(&message(&[61, NONE, 7, u32::MAX])).unwrap();
        }
        stream
    });
    let mut client = client.unwrap();
    client.wanted_nothing();
    assert_eq!(room(&mut client), 48_000);
    drop(server);
}

#[test]
fn where_the_server_is() {
    let far = |host: &str, port| Address::Far(host.into(), port);
    assert_eq!(parse("unix:/run/a/native"), [Address::Local("/run/a/native".into())]);
    assert_eq!(parse("{abc}unix:/run/ñ /b"), [Address::Local("/run/ñ".into()), Address::Local("/b".into())]);
    assert_eq!(parse("tcp:host:99 tcp4:host host"), [far("host", 99), far("host", 4713), far("host", 4713)]);
    assert_eq!(parse("tcp6:[::1]:99 tcp:::1 [::1]"), [far("::1", 99), far("::1", 4713), far("::1", 4713)]);
    assert_eq!(parse(" {} {abc tcp: host:99999 : tcp:[]"), [far("{abc", 4713)]);
}
