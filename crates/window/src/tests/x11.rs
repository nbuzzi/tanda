//! A small server at the other end of the socket. It reads what the crate sends as the document of the protocol says, and answers.
use crate::window::System;
use crate::x11::auth::{login, parse, Display};
use crate::x11::keymap::{character, Keymap};
use crate::x11::wire::{Connection, Stream};
use crate::x11::{scale_from, Client};
use crate::*;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Long enough for every computer
const LONG: Duration = Duration::from_secs(600);

fn late() -> Instant {
    Instant::now() + LONG
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks().0.iter().map(|b| u32::from_le_bytes(*b)).collect()
}

/// What the server says first: one screen of 800 by 600 with `depth` bits
fn greeting(depth: u8, big: bool) -> Vec<u8> {
    let mut b = vec![];
    let long = |b: &mut Vec<u8>, v: &[u32]| b.extend(v.iter().flat_map(|v| v.to_le_bytes()));
    let short = |b: &mut Vec<u8>, v: &[u16]| b.extend(v.iter().flat_map(|v| v.to_le_bytes()));
    long(&mut b, &[1, 0x40_0000, 0x1F_FFFF, 256]);
    short(&mut b, &[5, 4096]);
    b.extend([1, 2, big as u8, 0, 32, 32, 8, 255, 0, 0, 0, 0]);
    b.extend(b"Test!\0\0\0");
    b.extend([1, 1, 32, 0, 0, 0, 0, 0, depth, if depth == 24 { 32 } else { 16 }, 32, 0, 0, 0, 0, 0]);
    long(&mut b, &[77, 0, 0xFF_FFFF, 0x10, 0]);
    short(&mut b, &[800, 600, 200, 150, 1, 1]);
    long(&mut b, &[33]);
    b.extend([0, 0, depth, 2]);
    b.extend([1, 0, 0, 0, 0, 0, 0, 0]);
    b.extend([depth, 0, 1, 0, 0, 0, 0, 0]);
    long(&mut b, &[33]);
    b.extend([4, 8, 0, 1]);
    long(&mut b, &[0xFF_0000, 0xFF00, 0xFF, 0]);
    let mut all = vec![1, 0, 11, 0, 0, 0];
    all.extend(((b.len() / 4) as u16).to_le_bytes());
    all.extend(b);
    all
}

/// The keys of the test: 24 is q, 38 is a with AltGr, 48 the dead accents of Spanish, 47 ñ, 10 the digit 1, 87 a key of the number pad
fn signs(code: u8) -> [u32; 6] {
    match code {
        24 => [0x71, 0x51, 0x6CA, 0x6EA, 0x40, 0],
        38 => [0x61, 0x41, 0x61, 0x41, 0x1E6, 0x1C6],
        47 => [0xF1, 0xD1, 0, 0, 0, 0],
        48 => [0xFE51, 0xFE57, 0, 0, 0, 0],
        10 => [0x31, 0x21, 0, 0, 0, 0],
        65 => [0x20, 0, 0, 0, 0, 0],
        87 => [0xFF9C, 0xFFB1, 0, 0, 0, 0],
        92 => [0xFE03, 0, 0, 0, 0, 0],
        77 => [0xFF7F, 0, 0, 0, 0, 0],
        _ => [0; 6],
    }
}

/// In place of the density: a server without the extension for keyboards
const OLD: &str = "old";

/// Answers until the client is gone, and gives back everything that it asked for. So many times as `restless` says, somebody changes the
/// keyboard while the client asks for it.
fn serve(mut stream: UnixStream, greeting: Vec<u8>, dpi: &'static str, mut restless: usize) -> JoinHandle<Vec<Vec<u8>>> {
    std::thread::spawn(move || {
        let mut hello = [0; 12];
        stream.read_exact(&mut hello).unwrap();
        assert_eq!(hello[..6], [b'l', 0, 11, 0, 0, 0]);
        let [name, data] = [6, 8].map(|at| u16::from_le_bytes([hello[at], hello[at + 1]]) as usize);
        let mut login = vec![0; name.next_multiple_of(4) + data.next_multiple_of(4)];
        stream.read_exact(&mut login).unwrap();
        // In pieces, as a socket may give it
        for part in greeting.chunks(50) {
            stream.write_all(part).unwrap();
        }
        let (mut asked, mut atoms) = (vec![], 100u32);
        let mut head = [0; 4];
        while stream.read_exact(&mut head).is_ok() {
            let len = u16::from_le_bytes([head[2], head[3]]) as usize * 4;
            let mut request = head.to_vec();
            request.resize(len, 0);
            stream.read_exact(&mut request[4..]).unwrap();
            asked.push(request.clone());
            let mut answer = vec![1, 0];
            answer.extend((asked.len() as u16).to_le_bytes());
            answer.resize(32, 0);
            let mut more = vec![];
            match request[0] {
                16 => {
                    atoms += 1;
                    answer[8..12].copy_from_slice(&atoms.to_le_bytes());
                }
                20 => more = dpi.as_bytes().to_vec(),
                43 => {}
                98 => answer[8..11].copy_from_slice(&[(dpi != OLD) as u8, 135, 85]),
                // Which events are wanted: no answer
                135 if request[1] == 1 => continue,
                135 => answer[1] = 1,
                101 => {
                    if restless > 0 {
                        restless -= 1;
                        stream.write_all(&mapping()).unwrap();
                    }
                    answer[1] = 6;
                    let (first, count) = (request[4], request[5]);
                    assert_eq!((first, count), (8, 248));
                    more = (first..=255).flat_map(signs).flat_map(u32::to_le_bytes).collect();
                    // This key types a at first, and the next letter with each new keyboard.
                    let keyboards = asked.iter().filter(|r| r[0] == 101).count() as u8;
                    more[(26 - 8) * 6 * 4] = b'a' + keyboards - 1;
                }
                119 => {
                    answer[1] = 2;
                    // Shift, lock, control, alt, the lock of the numbers, nothing, nothing, AltGr
                    more = vec![50, 62, 66, 0, 37, 0, 64, 0, 77, 0, 0, 0, 0, 0, 92, 0];
                }
                _ => continue,
            }
            more.resize(more.len().next_multiple_of(4), 0);
            answer[4..8].copy_from_slice(&((more.len() / 4) as u32).to_le_bytes());
            answer.extend(more);
            stream.write_all(&answer).unwrap();
        }
        asked
    })
}

type Served = (Window, UnixStream, JoinHandle<Vec<Vec<u8>>>);

fn connect(options: Options, greeting: Vec<u8>, dpi: &'static str) -> Result<Served, Error> {
    connect_restless(options, greeting, dpi, 0)
}

fn connect_restless(options: Options, greeting: Vec<u8>, dpi: &'static str, restless: usize) -> Result<Served, Error> {
    let (mine, theirs) = UnixStream::pair().unwrap();
    let events = theirs.try_clone().unwrap();
    let server = serve(theirs, greeting, dpi, restless);
    let mut client = Client::start(Connection::start(Box::new(mine), 0, (b"name".to_vec(), b"secret".to_vec()), late())?, &options)?;
    client.patience(LONG);
    Ok((Window::on(Box::new(client), options).unwrap(), events, server))
}

fn open() -> Served {
    connect(Options { rate: 1000, ..Options::new("Señal €", 20, 10) }, greeting(24, false), "").unwrap()
}

/// Key, button, movement
fn packet(kind: u8, detail: u8, x: i16, y: i16, state: u16) -> [u8; 32] {
    let mut p = [0; 32];
    (p[0], p[1]) = (kind, detail);
    p[24..26].copy_from_slice(&x.to_le_bytes());
    p[26..28].copy_from_slice(&y.to_le_bytes());
    p[28..30].copy_from_slice(&state.to_le_bytes());
    p
}

/// Another layout, as a server with the extension says it. It does not send packet 34 to a client that has switched it on.
fn mapping() -> [u8; 32] {
    packet(85, 1, 0, 0, 0)
}

/// A packet with the number of the window at this place
fn about(kind: u8, at: usize) -> [u8; 32] {
    let mut p = packet(kind, 0, 0, 0, 0);
    p[at..at + 4].copy_from_slice(&0x40_0001u32.to_le_bytes());
    p
}

fn send(stream: &mut UnixStream, packets: &[[u8; 32]]) {
    stream.write_all(&packets.concat()).unwrap();
}

#[test]
fn a_window_is_made_and_named() {
    let (window, _, server) =
        connect(Options { resizable: false, ..Options::new("Señal €", 20, 10) }, greeting(24, false), "Xcursor.size:\t24\nXft.dpi:\t192\n")
            .unwrap();
    assert!(window.is_open());
    assert_eq!(window.scale(), 2.0);
    // The number is there until the program closes it.
    assert_eq!(window.handle(), Some(0x40_0001));
    let mut window = window;
    window.close();
    assert_eq!(window.handle(), None);
    drop(window);
    let asked = server.join().unwrap();
    let of = |code: u8| asked.iter().filter(|r| r[0] == code).collect::<Vec<_>>();
    let create = of(1)[0];
    let made = words(create);
    assert_eq!(made[1..5], [0x40_0001, 77, 0, 40 | 20 << 16]);
    assert_eq!(made[5..], [1 << 16, 0, 0x802, 0x10, 0x22_C04F]);
    // Atoms in the order in which they were asked for: 101 is WM_PROTOCOLS, 102 WM_DELETE_WINDOW, 103 _NET_WM_NAME, 104 UTF8_STRING.
    let properties = of(18);
    let property = |name: u32| *properties.iter().find(|p| words(p)[2] == name).unwrap();
    assert_eq!(words(property(101))[3..], [4, 32, 1, 102]);
    assert_eq!(words(property(39))[3..6], [31, 8, 7]);
    assert_eq!(property(39)[24..31], *b"Se\xF1al ?");
    assert_eq!(words(property(103))[3..6], [104, 8, 10]);
    assert_eq!(&property(103)[24..34], "Señal €".as_bytes());
    let hints = words(property(40));
    assert_eq!((hints.len(), hints[6], &hints[11..15]), (24, 0x30, &[40, 20, 40, 20][..]));
    assert_eq!(words(of(8)[0]), [8 | 2 << 16, 0x40_0001]);
    // The keyboard does not send a release for each repetition.
    assert_eq!(words(of(135)[1])[1..4], [0x100, 1, 1]);
    // It wants to know of a new keyboard and of another layout, and of each part of them.
    assert_eq!(of(135)[2], &[135, 1, 4, 0, 0, 1, 3, 0, 0, 0, 3, 0, 0xFF, 0, 0xFF, 0]);
}

#[test]
fn a_frame_arrives_in_pieces_that_fit() {
    let (mut window, _, server) = connect(Options { rate: 1000, ..Options::new("", 90, 70) }, greeting(24, false), "").unwrap();
    for y in 0..70 {
        window.canvas().rect(Rect::new(0.0, y as f64, 90.0, 1.0), Color::rgb(y, 2, 3));
    }
    window.show().unwrap();
    drop(window);
    let asked = server.join().unwrap();
    let images: Vec<_> = asked.iter().filter(|r| r[0] == 72).collect();
    // 4096 words for a request, 6 of them for its head: 45 rows of 90 pixels
    assert_eq!(images.len(), 2);
    let mut top = 0;
    for image in images {
        let head = words(&image[..24]);
        assert_eq!((image[1], &head[1..3], head[4], head[5]), (2, &[0x40_0001, 0x40_0002][..], top << 16, 24 << 8));
        assert_eq!(head[3] & 0xFFFF, 90);
        let rows = head[3] >> 16;
        assert_eq!(image.len() as u32, 24 + rows * 90 * 4);
        for (i, pixel) in words(&image[24..]).into_iter().enumerate() {
            assert_eq!(pixel, (top + i as u32 / 90) << 16 | 0x0203);
        }
        top += rows;
    }
    assert_eq!(top, 70);
}

#[test]
fn a_server_with_the_other_order_of_bytes() {
    let (mut window, _, server) = connect(Options { rate: 1000, ..Options::new("", 1, 1) }, greeting(24, true), "").unwrap();
    window.canvas().clear(Color::rgb(1, 2, 3));
    window.show().unwrap();
    drop(window);
    let asked = server.join().unwrap();
    assert_eq!(asked.iter().find(|r| r[0] == 72).unwrap()[24..], [0, 1, 2, 3]);
}

#[test]
fn what_the_user_does() {
    let (mut window, mut stream, _server) = open();
    send(
        &mut stream,
        &[
            packet(9, 3, 0, 0, 0),
            packet(2, 24, 0, 0, 0),
            packet(2, 10, 0, 0, 1),
            packet(3, 10, 0, 0, 0),
            packet(4, 1, 3, 4, 0),
            packet(4, 4, 3, 4, 0),
            packet(5, 4, 3, 4, 0),
            packet(4, 9, 3, 4, 0),
            // Sent by another program: the highest bit says so
            packet(6 | 0x80, 0, -5, 6, 0),
        ],
    );
    window.pump().unwrap();
    let input = window.input();
    assert!(window.is_focused() && input.held(Key::Q) && input.pressed(Key::Digit1) && !input.held(Key::Digit1));
    assert_eq!((input.text(), input.wheel(), input.mouse()), ("q!", (0.0, 1.0), (-4.5, 6.5)));
    assert!(input.button_held(Button::Left));
    // The focus goes to a part of the window: nothing. It goes away: all keys are up.
    send(&mut stream, &[packet(10, 2, 0, 0, 0)]);
    window.pump().unwrap();
    assert!(window.is_focused() && window.input().held(Key::Q));
    let mut resized = packet(22, 0, 0, 0, 0);
    resized[8..12].copy_from_slice(&0x40_0001u32.to_le_bytes());
    resized[20..24].copy_from_slice(&[40, 0, 20, 0]);
    let mut close = packet(33, 32, 0, 0, 0);
    close[8..16].copy_from_slice(&[101, 0, 0, 0, 102, 0, 0, 0]);
    send(&mut stream, &[packet(10, 3, 0, 0, 0), resized]);
    window.pump().unwrap();
    assert!(!window.is_focused() && window.input().released(Key::Q) && window.is_open());
    assert_eq!(window.input().mouse(), (-2.25, 3.25));
    // Half of a packet is not an event yet.
    stream.write_all(&close[..20]).unwrap();
    window.pump().unwrap();
    assert!(window.is_open());
    stream.write_all(&close[20..]).unwrap();
    window.pump().unwrap();
    assert!(!window.is_open());
}

#[test]
fn a_new_keyboard_is_asked_for_and_no_event_gets_lost() {
    let (mut window, mut stream, server) = open();
    send(&mut stream, &[mapping(), packet(2, 24, 0, 0, 0)]);
    window.pump().unwrap();
    assert_eq!(window.input().text(), "q");
    drop(window);
    assert_eq!(server.join().unwrap().iter().filter(|r| r[0] == 101).count(), 2);
}

fn keymap() -> Keymap {
    let mut keymap = Keymap { first: 8, each: 6, signs: (8..=255).flat_map(signs).collect(), ..Keymap::default() };
    keymap.modifiers([[50, 62], [66, 0], [37, 0], [64, 0], [77, 0], [0, 0], [0, 0], [92, 0]].iter().map(|l| &l[..]));
    keymap
}

fn typed(keymap: &mut Keymap, keys: &[(u8, u16)]) -> String {
    keys.iter().flat_map(|(code, state)| keymap.typed(*code, *state)).flatten().collect()
}

#[test]
fn what_keys_type() {
    let [shift, lock, control, alt, numbers, alt_gr, second] = [1u16, 2, 4, 8, 16, 128, 1 << 13];
    let mut map = keymap();
    assert_eq!((map.third, map.numbers), (128, 16));
    let mut one = |code, state| typed(&mut map, &[(code, state)]);
    assert_eq!([one(47, 0), one(47, shift), one(47, lock), one(47, lock | shift)], ["ñ", "Ñ", "Ñ", "ñ"]);
    assert_eq!([one(10, 0), one(10, shift), one(10, lock)], ["1", "!", "1"]);
    assert_eq!([one(24, alt_gr), one(24, alt_gr | shift), one(38, alt_gr), one(38, alt_gr | shift)], ["@", "@", "ć", "Ć"]);
    assert_eq!([one(24, second), one(24, second | shift), one(47, second)], ["й", "Й", "ñ"]);
    assert_eq!([one(87, 0), one(87, numbers), one(87, numbers | shift)], ["", "1", ""]);
    // Shortcuts are not text, but AltGr with control is.
    assert_eq!([one(24, control), one(24, alt), one(24, control | alt_gr)], ["", "", "@"]);
    assert_eq!([one(0, 0), one(7, 0), one(255, 0)], ["", "", ""]);
    let mut none = Keymap::default();
    assert_eq!(typed(&mut none, &[(24, 0), (255, 0xFFFF)]), "");
}

#[test]
fn dead_keys_wait_for_their_letter() {
    let mut map = keymap();
    let mut all = |keys: &[(u8, u16)]| typed(&mut map, keys);
    assert_eq!(all(&[(48, 0), (38, 0), (38, 0)]), "áa");
    assert_eq!(all(&[(48, 0), (38, 1), (48, 1), (38, 0)]), "Áä");
    assert_eq!(all(&[(48, 0), (65, 0)]), "´");
    assert_eq!(all(&[(48, 0), (24, 0)]), "´q");
    assert_eq!(all(&[(48, 0), (48, 0), (38, 0)]), "´a");
    assert_eq!(all(&[(48, 0), (48, 1), (38, 0)]), "´ä");
    // A key without text, such as shift, does not take it.
    assert_eq!(all(&[(48, 0), (92, 0), (38, 1)]), "Á");
}

#[test]
fn signs_are_characters() {
    let some = [(0x1A3, 'Ł'), (0x1FF, '˙'), (0x2B9, 'ı'), (0x3FF, '˙'), (0x3BD, 'Ŋ'), (0x6C1, 'а'), (0x6FF, 'Ъ'), (0x6B1, 'Ђ')];
    let more = [(0x7C1, 'Α'), (0x7D9, 'Ω'), (0x7E1, 'α'), (0x7F3, 'ς'), (0x7F9, 'ω'), (0xCE0, 'א'), (0xCFA, 'ת'), (0xDA1, 'ก')];
    let last =
        [(0x20AC, '€'), (0x0100_4E2D, '中'), (0x0101_F600, '😀'), (0xFFB9, '9'), (0xFFAF, '/'), (0x5AC, '،'), (0x8FB, '←'), (0x8FE, '↓')];
    let last = last.into_iter().chain([(0xAC3, '⅛'), (0xAC4, '⅜'), (0xAC5, '⅝'), (0xAC6, '⅞'), (0xAC9, '™')]);
    for (sign, c) in some.into_iter().chain(more).chain(last) {
        assert_eq!(character(sign), Some(c), "{sign:x}");
    }
    for none in [0, 0x1F, 0x7F, 0x7D3, 0x2A5, 0xFF0D, 0xFFE1, 0x0100_D800, u32::MAX] {
        assert_eq!(character(none), None, "{none:x}");
    }
    (0..0x2_0000).for_each(|sign| assert!(character(sign).is_none_or(|c| c != '□')));
}

#[test]
fn servers_that_are_broken_or_hostile() {
    let start = |bytes: Vec<u8>| {
        let (mine, mut theirs) = UnixStream::pair().unwrap();
        theirs.write_all(&bytes).unwrap();
        theirs.shutdown(std::net::Shutdown::Write).unwrap();
        Connection::start(Box::new(mine), 0, Default::default(), late()).map(|_| ()).map_err(|e| e.to_string())
    };
    assert_eq!(start(greeting(24, false)), Ok(()));
    let whole = greeting(24, false);
    for len in 0..whole.len() {
        assert!(start(whole[..len].to_vec()).is_err(), "{len}");
        // The same with a length that is right for what is left
        if len >= 8 && len % 4 == 0 {
            let mut short = whole[..len].to_vec();
            short[6..8].copy_from_slice(&((len as u16 - 8) / 4).to_le_bytes());
            let _ = start(short);
        }
    }
    let mut refused = vec![0, 10, 11, 0, 0, 0, 3, 0];
    refused.extend(b"\x1b[2J \x07!\n\n\n\0\0");
    assert_eq!(start(refused).unwrap_err(), "the X server does not let this program in: [2J  !");
    assert!(start(greeting(16, false)).unwrap_err().contains("16 bits"));

    // Events that claim to be longer than anything, errors, and the end
    let after = |bytes: &[u8]| {
        let (mut window, mut stream, _server) = open();
        stream.write_all(bytes).unwrap();
        let result = window.pump();
        assert_eq!(window.is_open(), result.is_ok());
        result.map_err(|e| e.to_string())
    };
    let mut long = [0; 32];
    long[0] = 35;
    long[4..8].fill(255);
    assert!(after(&long).unwrap_err().contains("too long"));
    let mut error = [0; 32];
    (error[1], error[10]) = (3, 72);
    assert!(after(&error).unwrap_err().contains("error 3 for request 72"));
    for kind in 2..=127 {
        assert!(kind == 35 || after(&[&[kind][..], &[255; 31][..]].concat()).is_ok(), "{kind}");
    }
    let (mut window, stream, server) = open();
    stream.shutdown(std::net::Shutdown::Both).unwrap();
    server.join().unwrap();
    assert!(matches!(window.show(), Err(Error::Lost(_))));
    assert!(!window.is_open());
}

#[test]
fn where_the_server_is() {
    let here = |number, screen| Some(Display { host: None, number, screen });
    let there = |host: &str, number| Some(Display { host: Some(host.into()), number, screen: 0 });
    assert_eq!(parse(":0"), here(0, 0));
    assert_eq!(parse(":10.2"), here(10, 2));
    assert_eq!(parse("unix:1"), here(1, 0));
    assert_eq!(parse("localhost:10.0"), there("localhost", 10));
    assert_eq!(parse("tcp/box:1"), there("box", 1));
    assert_eq!(parse("[::1]:0"), there("::1", 0));
    for wrong in ["", "0", ":", ":x", ":0.x", ":-1", ":70000", ":ñ"] {
        assert_eq!(parse(wrong), None, "{wrong}");
    }
}

#[test]
fn the_key_to_the_server() {
    let entry = |family: u16, address: &str, number: &str, kind: &str, secret: &str| {
        let text = |t: &str| [&(t.len() as u16).to_be_bytes()[..], t.as_bytes()].concat();
        [family.to_be_bytes().to_vec(), text(address), text(number), text(kind), text(secret)].concat()
    };
    const COOKIE: &str = "MIT-MAGIC-COOKIE-1";
    let file = [
        entry(0, "other", "0", COOKIE, "far"),
        entry(256, "here", "0", "ANOTHER", "kind"),
        entry(65_535, "", "", COOKIE, "any"),
        entry(256, "here", "0", COOKIE, "right"),
        entry(256, "here", "1", COOKIE, "one"),
    ];
    let secret = |file: &[u8], name: &str, number| String::from_utf8(login(file, name, number, None).1).unwrap();
    let whole = file.concat();
    assert_eq!(secret(&whole, "here", 0), "right");
    assert_eq!(secret(&whole, "here", 1), "one");
    assert_eq!(secret(&whole, "elsewhere", 0), "any");
    // A key for an address is not for this computer, and this one has another name now.
    assert_eq!(secret(&file[0], "here", 0), "");
    assert_eq!(secret(&file[3], "elsewhere", 0), "right");
    assert_eq!(login(&file[3], "here", 5, None), Default::default());
    // Cut anywhere, it is only shorter.
    (0..whole.len()).for_each(|len| drop(login(&whole[..len], "here", 0, None)));
}

#[test]
fn density_from_the_resources() {
    assert_eq!(scale_from("a: b\nXft.dpi:\t144\n"), 1.5);
    assert_eq!(scale_from("Xft.dpi: 96"), 1.0);
    for wrong in ["", "Xft.dpi:", "Xft.dpi: x", "Xft.dpi: 0", "Xft.dpi: -96", "Xft.dpi: nan", "Xft.dpi: 1e9"] {
        assert_eq!(scale_from(wrong), 1.0, "{wrong}");
    }
}

#[test]
fn a_key_goes_only_to_its_computer() {
    let entry = |family: u16, address: &[u8], secret: &str| {
        let text = |t: &[u8]| [&(t.len() as u16).to_be_bytes()[..], t].concat();
        [family.to_be_bytes().to_vec(), text(address), text(b"7"), text(b"MIT-MAGIC-COOKIE-1"), text(secret.as_bytes())].concat()
    };
    let six = [&[0x20, 1, 0xD, 0xB8][..], &[0; 11], &[1]].concat();
    let local = entry(256, b"here", "local");
    let addresses = [entry(0, &[127, 0, 0, 1], "loop"), entry(0, &[192, 0, 2, 1], "far"), entry(6, &six, "six")].concat();
    let whole = [local.clone(), addresses.clone()].concat();
    let secret = |file: &[u8], peer: &str| {
        let peer = (!peer.is_empty()).then(|| peer.parse().unwrap());
        String::from_utf8(login(file, "here", 7, peer).1).unwrap()
    };
    let asked = ["", "127.0.0.1", "192.0.2.1", "2001:db8::1", "192.0.2.2", "::ffff:192.0.2.1"].map(|peer| secret(&whole, peer));
    assert_eq!(asked, ["local", "loop", "far", "six", "", "far"]);
    // ssh leaves a key for this computer, and its server listens on an address of it.
    assert_eq!(["127.0.0.1", "::1", "192.0.2.1"].map(|peer| secret(&local, peer)), ["local", "local", ""]);
    assert_eq!(secret(&addresses, ""), "");
}

/// Looks for events until the program sees what it waits for.
fn until(window: &mut Window, seen: impl Fn(&Window) -> bool) {
    while !seen(window) {
        window.pump().unwrap();
        std::thread::yield_now();
    }
}

#[test]
fn a_mouse_that_never_rests() {
    let (mut window, mut stream, _server) = open();
    send(&mut stream, &[packet(2, 24, 0, 0, 0)]);
    let mut other = stream.try_clone().unwrap();
    let writer = std::thread::spawn(move || {
        let moves: Vec<_> = (0..110_000).map(|i| packet(6, 0, (i % 100) as i16, 1, 0)).collect();
        send(&mut other, &moves);
        send(&mut other, &[packet(6, 0, 7, 8, 0), packet(4, 3, 7, 8, 0)]);
    });
    // The program looks only when a picture is shown, and here not before the sender waits for it.
    until(&mut window, |w| w.input().button_held(Button::Right));
    assert_eq!((window.input().mouse(), window.input().held(Key::Q)), ((7.5, 8.5), true));
    writer.join().unwrap();
}

#[test]
fn too_much_input_is_forgotten_and_no_key_hangs() {
    let (mine, theirs) = UnixStream::pair().unwrap();
    let mut stream = theirs.try_clone().unwrap();
    let _server = serve(theirs, greeting(24, false), "", 0);
    let options = Options::new("", 20, 10);
    let mut client = Client::start(Connection::start(Box::new(mine), 0, Default::default(), late()).unwrap(), &options).unwrap();
    // All of it comes while the client waits for an answer.
    client.flood((0..150_000).map(|i| packet(if i % 2 == 0 { 4 } else { 5 }, 1, 0, 0, 0).to_vec()), packet(2, 24, 0, 0, 0).to_vec());
    let mut window = Window::on(Box::new(client), options).unwrap();
    assert!(!window.input().held(Key::Q));
    send(&mut stream, &[packet(2, 10, 0, 0, 0)]);
    until(&mut window, |w| w.input().held(Key::Digit1));
}

#[test]
fn too_much_of_anything_else_leaves_what_is_true_now() {
    let (mine, theirs) = UnixStream::pair().unwrap();
    let _server = serve(theirs, greeting(24, false), "", 0);
    let options = Options::new("", 20, 10);
    let mut client = Client::start(Connection::start(Box::new(mine), 0, Default::default(), late()).unwrap(), &options).unwrap();
    // The focus comes and goes, and it came last.
    client.flood((0..250_001).map(|i| packet(if i % 2 == 0 { 9 } else { 10 }, 3, 0, 0, 0).to_vec()), packet(9, 3, 0, 0, 0).to_vec());
    assert!(client.waiting() <= 100_000);
    let window = Window::on(Box::new(client), options).unwrap();
    assert!(window.is_open() && window.is_focused());
}

#[test]
fn a_window_that_comes_to_light_shows_its_picture() {
    let (mut window, mut stream, server) = open();
    window.canvas().clear(Color::rgb(1, 2, 3));
    window.show().unwrap();
    let mut first = about(12, 4);
    first[16] = 1;
    send(&mut stream, &[first, about(12, 4)]);
    window.pump().unwrap();
    window.pump().unwrap();
    drop(window);
    let asked = server.join().unwrap();
    let images: Vec<_> = asked.iter().filter(|r| r[0] == 72).collect();
    assert_eq!(images.len(), 2);
    assert_eq!(images[0], images[1]);
}

#[test]
fn a_window_that_was_covered_shows_the_last_picture() {
    let (mut window, mut stream, server) = open();
    for red in [1, 2] {
        window.canvas().clear(Color::rgb(red, 0, 0));
        window.show().unwrap();
    }
    // Drawn and not shown yet: it is not for the screen.
    window.canvas().clear(Color::rgb(3, 0, 0));
    for _ in 0..2 {
        // Uncovered, with a part in another message each time
        send(&mut stream, &[about(12, 4)]);
        window.pump().unwrap();
    }
    window.show().unwrap();
    drop(window);
    let asked = server.join().unwrap();
    let seen: Vec<_> = asked.iter().filter(|r| r[0] == 72).map(|r| r[24 + 2]).collect();
    assert_eq!(seen, [1, 2, 2, 2, 3]);
}

#[test]
fn a_picture_wider_than_a_message() {
    let (mut window, mut stream, server) = connect(Options { rate: 1000, ..Options::new("", 5000, 2) }, greeting(24, false), "").unwrap();
    let mut size = about(22, 8);
    size[20..24].copy_from_slice(&[0x88, 0x13, 2, 0]);
    for x in 0..5000 {
        window.canvas().rect(Rect::new(x as f64, 1.0, 1.0, 1.0), Color::rgb((x >> 8) as u8, x as u8, 1));
    }
    // The screen of the test is small, and so is the window at first.
    send(&mut stream, &[size]);
    window.pump().unwrap();
    window.show().unwrap();
    drop((window, stream));
    let asked = server.join().unwrap();
    let mut seen = vec![9; 10_000];
    for image in asked.iter().filter(|r| r[0] == 72) {
        assert!(image.len() <= 4096 * 4);
        let head = words(&image[..24]);
        let (width, left, top) = (head[3] as usize & 0xFFFF, head[4] as usize & 0xFFFF, head[4] as usize >> 16);
        for (i, pixel) in words(&image[24..]).into_iter().enumerate() {
            seen[(top + i / width) * 5000 + left + i % width] = pixel;
        }
    }
    let wanted: Vec<u32> = (0..10_000u32).map(|i| if i < 5000 { 0 } else { (i - 5000) << 8 | 1 }).collect();
    assert_eq!(seen, wanted);
}

#[test]
fn another_program_takes_the_keyboard_for_a_moment() {
    let (mut window, mut stream, _server) = open();
    let focus = |kind: u8, mode: u8| {
        let mut p = packet(kind, 3, 0, 0, 0);
        p[8] = mode;
        p
    };
    send(&mut stream, &[focus(9, 0), packet(2, 24, 0, 0, 0), packet(2, 38, 0, 0, 0), focus(10, 1)]);
    window.pump().unwrap();
    assert!(window.is_focused() && window.input().held(Key::Q) && window.input().held(Key::A));
    // It gives it back, and the server says which keys are down now: only q, and one that the window never saw.
    let mut keys = [0; 32];
    keys[0] = 11;
    keys[24 / 8] |= 1 << (24 % 8);
    keys[10 / 8] |= 1 << (10 % 8);
    send(&mut stream, &[focus(9, 2), keys]);
    window.pump().unwrap();
    let input = window.input();
    assert!(window.is_focused() && input.held(Key::Q) && input.released(Key::A) && !input.held(Key::A) && !input.held(Key::Digit1));
    // The focus really went away while the keyboard was taken.
    send(&mut stream, &[focus(10, 1), focus(10, 3)]);
    window.pump().unwrap();
    assert!(!window.is_focused() && window.input().released(Key::Q));
}

#[test]
fn another_layout_while_the_window_is_open() {
    let (mut window, mut stream, _server) = open();
    let key = packet(2, 26, 0, 0, 0);
    let up = packet(3, 26, 0, 0, 0);
    // Also when the key comes right behind the change, as programs that type do it
    send(&mut stream, &[packet(2, 24, 0, 0, 0), key, up, mapping(), key, up]);
    window.pump().unwrap();
    assert_eq!(window.input().text(), "qab");
    send(&mut stream, &[mapping()]);
    window.pump().unwrap();
    send(&mut stream, &[key]);
    window.pump().unwrap();
    assert_eq!(window.input().text(), "c");
    assert!(window.input().held(Key::Q) && window.input().held(Key::E), "a new layout lets no key go");
}

#[test]
fn every_way_to_say_that_the_keyboard_is_another_one() {
    let key = packet(2, 26, 0, 0, 0);
    let old = |request: u8| {
        let mut p = packet(34, 0, 0, 0, 0);
        p[4] = request;
        p
    };
    // A new keyboard, a new layout, and the lights, which change nothing
    for (dpi, change, text) in [
        ("", packet(85, 0, 0, 0, 0), "b"),
        ("", mapping(), "b"),
        ("", packet(85, 4, 0, 0, 0), "a"),
        ("", packet(86, 1, 0, 0, 0), "a"),
        (OLD, old(1), "b"),
        (OLD, old(2), "a"),
        (OLD, mapping(), "a"),
    ] {
        let (mut window, mut stream, _server) =
            connect(Options { rate: 1000, ..Options::new("", 20, 10) }, greeting(24, false), dpi).unwrap();
        send(&mut stream, &[change, key]);
        window.pump().unwrap();
        assert_eq!(window.input().text(), text, "{:?}", &change[..5]);
    }
}

#[test]
fn a_keyboard_that_changes_all_the_time() {
    let options = Options { rate: 1000, ..Options::new("", 20, 10) };
    let (mut window, mut stream, server) = connect_restless(options, greeting(24, false), "", 500).unwrap();
    send(&mut stream, &[mapping(), packet(2, 24, 0, 0, 0)]);
    window.pump().unwrap();
    assert_eq!(window.input().text(), "q");
    drop(window);
    assert!(server.join().unwrap().iter().filter(|r| r[0] == 101).count() < 30);
}

/// Says hello, and then sends answers without a pause
struct Talker {
    hello: Vec<u8>,
    sent: Arc<AtomicUsize>,
}

/// So much it sends at most, so that the test ends also when it fails.
const ALL: usize = 100 << 20;

impl Read for Talker {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        if self.hello.is_empty() {
            if self.sent.load(SeqCst) >= ALL {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            self.hello = vec![0; 4096];
            self.hello[0] = 1;
            self.hello[4..8].copy_from_slice(&((4096u32 - 32) / 4).to_le_bytes());
        }
        let count = to.len().min(self.hello.len());
        to[..count].copy_from_slice(&self.hello[..count]);
        self.hello.drain(..count);
        self.sent.fetch_add(count, SeqCst);
        Ok(count)
    }
}

impl Write for Talker {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Stream for Talker {
    fn wait(&self, _: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn answers_that_nobody_wants_do_not_stop_the_program() {
    let sent = Arc::<AtomicUsize>::default();
    let talker = Talker { hello: greeting(24, false), sent: sent.clone() };
    let mut server = Connection::start(Box::new(talker), 0, Default::default(), late()).unwrap();
    server.read().unwrap();
    assert!(sent.load(SeqCst) < ALL / 2);
}

#[test]
fn a_window_that_somebody_destroyed_is_closed() {
    for code in [3, 9] {
        let (mut window, mut stream, _server) = open();
        let mut error = [0; 32];
        (error[1], error[10]) = (code, 72);
        send(&mut stream, &[about(17, 8), error]);
        assert_eq!(window.pump(), Ok(()));
        assert!(!window.is_open());
    }
}

/// A time that passes only when a test says so. Whether something is too late does not depend on how busy the computer is.
#[derive(Clone)]
struct Clock(Instant, Arc<AtomicUsize>);

impl Clock {
    fn new() -> Clock {
        Clock(Instant::now(), Arc::default())
    }

    fn now(&self) -> Instant {
        self.0 + Duration::from_millis(self.1.load(SeqCst) as u64)
    }
}

/// A line that carries so many bytes at once and takes `rest` ms of its clock for them, or everything in no time when it is 0
struct Narrow {
    stream: UnixStream,
    most: Arc<AtomicUsize>,
    rest: usize,
    clock: Clock,
}

impl Narrow {
    fn turn(&self, len: usize) -> usize {
        match self.most.load(SeqCst) {
            0 => len,
            most => {
                self.clock.1.fetch_add(self.rest, SeqCst);
                most.min(len)
            }
        }
    }
}

impl Read for Narrow {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let count = self.turn(to.len());
        self.stream.read(&mut to[..count])
    }
}

impl Write for Narrow {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let count = self.turn(bytes.len());
        self.stream.write(&bytes[..count])
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Stream for Narrow {
    /// The thread at the other end may be slow on a busy computer, and that is no part of the test.
    fn wait(&self, longest: Option<Duration>) -> std::io::Result<()> {
        self.stream.wait(longest.map(|_| LONG))
    }

    fn now(&self) -> Instant {
        self.clock.now()
    }
}

const SHORT: Duration = Duration::from_millis(100);

#[test]
fn a_server_that_is_too_slow() {
    // Each byte comes in time, and all of them together do not.
    let (mine, mut theirs) = UnixStream::pair().unwrap();
    let hello = greeting(24, false);
    theirs.write_all(&hello).unwrap();
    let clock = Clock::new();
    let end = clock.now() + 5 * SHORT;
    let narrow = Narrow { stream: mine, most: Arc::new(AtomicUsize::new(1)), rest: 5, clock: clock.clone() };
    let result = Connection::start(Box::new(narrow), 0, Default::default(), end).map(|_| ());
    assert!(result.unwrap_err().to_string().contains("does not answer"));
    assert!(clock.now() == end && hello.len() * 5 > 500);
    // It says hello and then takes in nothing. This is a real socket, and nobody reads, so it does not matter how long anything takes.
    let (mine, mut theirs) = UnixStream::pair().unwrap();
    theirs.write_all(&greeting(24, false)).unwrap();
    let mut server = Connection::start(Box::new(mine), 0, Default::default(), late()).unwrap();
    server.end = Some(Instant::now() + SHORT);
    assert!(server.write(&vec![0; 20 << 20]).unwrap_err().to_string().contains("does not take in"));
}

/// This program is stopped for an hour in every second turn, as with Ctrl+Z, and then the system says that it was interrupted.
struct Stopped(UnixStream, Clock, usize);

impl Stopped {
    fn turn(&mut self) -> std::io::Result<()> {
        self.2 += 1;
        if self.2.is_multiple_of(2) {
            return Ok(());
        }
        self.1 .1.fetch_add(3_600_000, SeqCst);
        Err(std::io::ErrorKind::Interrupted.into())
    }
}

impl Read for Stopped {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        self.turn()?;
        self.0.read(to)
    }
}

impl Write for Stopped {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.turn()?;
        self.0.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Stream for Stopped {
    fn wait(&self, longest: Option<Duration>) -> std::io::Result<()> {
        self.0.wait(longest.map(|_| LONG))
    }

    fn now(&self) -> Instant {
        self.1.now()
    }
}

#[test]
fn a_program_that_was_stopped_does_not_blame_the_server() {
    for one_look in [false, true] {
        let (mine, mut theirs) = UnixStream::pair().unwrap();
        theirs.write_all(&greeting(24, false)).unwrap();
        let clock = Clock::new();
        let soon = || clock.now() + Duration::from_secs(10);
        let mut server = Connection::start(Box::new(Stopped(mine, clock.clone(), 0)), 0, Default::default(), soon()).unwrap();
        server.end = one_look.then(soon);
        // The answers are there already.
        for number in 1..4 {
            let mut answer = [0; 32];
            (answer[0], answer[2]) = (1, number);
            theirs.write_all(&answer).unwrap();
            assert_eq!(server.ask(crate::x11::wire::Request::new(43, 0)).unwrap(), answer, "{one_look}");
        }
        assert!(clock.now() - clock.0 > Duration::from_secs(8 * 3600));
    }
}

#[test]
fn a_few_bytes_at_a_time_have_an_end_too() {
    // All of it would take 10 s, and no single byte is late.
    let bytes = vec![0; 10_000];
    for end in [Some(SHORT), None] {
        let (mine, mut theirs) = UnixStream::pair().unwrap();
        theirs.write_all(&greeting(24, false)).unwrap();
        let (most, clock) = (Arc::<AtomicUsize>::default(), Clock::new());
        let narrow = Narrow { stream: mine, most: most.clone(), rest: 1, clock: clock.clone() };
        let mut server = Connection::start(Box::new(narrow), 0, Default::default(), late()).unwrap();
        // The hello of the client
        theirs.read_exact(&mut [0; 12]).unwrap();
        most.store(1, SeqCst);
        server.patience = SHORT;
        server.end = end.map(|time| clock.now() + time);
        assert!(server.write(&bytes).unwrap_err().to_string().contains("does not take in"), "{end:?}");
        drop(server);
        assert_eq!(std::io::copy(&mut theirs, &mut std::io::sink()).unwrap(), 100, "one byte for each millisecond");
    }
}

#[test]
fn a_server_that_takes_nothing_is_given_up_at_once_for_big_pictures_too() {
    let (mine, mut theirs) = UnixStream::pair().unwrap();
    theirs.write_all(&greeting(24, false)).unwrap();
    let mut server = Connection::start(Box::new(mine), 0, Default::default(), late()).unwrap();
    server.patience = SHORT;
    server.end = None;
    // On a line that is only slow, this much may take 128 s.
    let start = Instant::now();
    assert!(server.write(&vec![0; 32 << 20]).unwrap_err().to_string().contains("does not take in"));
    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
}

#[test]
fn a_picture_that_is_sent_again_has_the_time_of_a_picture() {
    let (mine, theirs) = UnixStream::pair().unwrap();
    let mut events = theirs.try_clone().unwrap();
    let server = serve(theirs, greeting(24, false), "", 0);
    let most = Arc::<AtomicUsize>::default();
    let clock = Clock::new();
    let narrow = Narrow { stream: mine, most: most.clone(), rest: 10, clock: clock.clone() };
    let connection = Connection::start(Box::new(narrow), 0, (b"name".to_vec(), b"secret".to_vec()), late()).unwrap();
    let mut client = Client::start(connection, &Options::new("", 500, 500)).unwrap();
    client.show(&[0; 250_000], 500, 500).unwrap();
    // 1 MB in 16 parts takes longer than one look may, and much less than a picture may. The time is that of the test.
    most.store(64 << 10, SeqCst);
    client.patience(SHORT);
    let start = clock.now();
    send(&mut events, &[about(12, 4)]);
    assert_eq!(client.events(&mut vec![]), Ok(()));
    assert!(clock.now() - start > SHORT);
    drop(client);
    let asked = server.join().unwrap();
    let sent: usize = asked.iter().filter(|r| r[0] == 72).map(|r| r.len() - 24).sum();
    assert_eq!(sent, 2 * 1_000_000);
}

#[test]
fn each_address_gets_its_time() {
    use crate::x11::auth::first;
    let times = std::cell::RefCell::new(vec![]);
    let dead = |_: &i32, time: Duration| -> std::io::Result<()> {
        times.borrow_mut().push(time);
        Err(std::io::ErrorKind::TimedOut.into())
    };
    assert!(first(&[1, 2, 3], Instant::now() + LONG, dead).is_err());
    let times = times.take();
    // None of them waited here, so the last one has all that is left.
    assert!(times[0] <= LONG / 3 && times[1] <= LONG / 2 && times[2] <= LONG && times.len() == 3, "{times:?}");
    let second = first(&[1, 2, 3], Instant::now() + LONG, |n, _| if *n == 2 { Ok(*n) } else { Err(std::io::ErrorKind::TimedOut.into()) });
    assert_eq!(second.unwrap(), 2);
    assert!(first(&[], Instant::now() + LONG, |_: &i32, _| Ok(())).is_err());
}

#[test]
fn a_socket_that_nobody_accepts_has_an_end() {
    use crate::x11::auth::Tries;
    let tries = Tries::new();
    let (hold, held) = std::sync::mpsc::channel::<i32>();
    let stuck = tries.in_time("a", SHORT, move || held.recv().map_err(std::io::Error::other));
    assert_eq!(stuck.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
    // The next one waits for the same thread, and one for another server does not.
    let again = tries.in_time("a", SHORT, || panic!("one thread is enough"));
    assert_eq!(again.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
    assert_eq!(tries.in_time("b", LONG, || Ok(5)).unwrap(), 5);
    hold.send(6).unwrap();
    assert_eq!(tries.in_time("a", LONG, || Ok(6)).unwrap(), 6);
    assert_eq!(tries.in_time("a", LONG, || Ok(7)).unwrap(), 7);
}

/// Takes everything, and says how much came at once.
struct Taker {
    hello: Vec<u8>,
    most: Arc<AtomicUsize>,
}

impl Read for Taker {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let count = to.len().min(self.hello.len());
        to[..count].copy_from_slice(&self.hello[..count]);
        self.hello.drain(..count);
        Ok(count)
    }
}

impl Write for Taker {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.most.fetch_max(bytes.len(), SeqCst);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Stream for Taker {
    fn wait(&self, _: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_big_picture_goes_out_in_pieces() {
    let most = Arc::new(AtomicUsize::new(0));
    let taker = Taker { hello: greeting(24, false), most: most.clone() };
    let mut server = Connection::start(Box::new(taker), 0, (vec![], vec![]), late()).unwrap();
    server.write(&vec![0; 1 << 20]).unwrap();
    assert_eq!(most.load(SeqCst), crate::x11::wire::PIECE);
}

/// A socket that takes a piece in two parts waits twice as long as it was told. Then there is a moment with room for the first part only.
#[cfg(target_os = "linux")]
#[test]
fn a_piece_goes_into_a_socket_whole_or_not_at_all() {
    use crate::x11::wire::PIECE;
    for room in 0..24 {
        let (mut ours, mut server) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        while ours.write(&[0; 4096]).is_ok() {}
        for _ in 0..room {
            server.read_exact(&mut [0; 4096]).unwrap();
        }
        match ours.write(&vec![0; PIECE]) {
            Ok(count) => assert_eq!(count, PIECE, "with room for {room} small ones"),
            Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock),
        }
    }
}

#[test]
fn a_file_of_keys_is_a_small_file() {
    use crate::x11::auth::read_keys;
    assert_eq!(read_keys("/dev/zero".as_ref()), b"");
    assert_eq!(read_keys("/".as_ref()), b"");
    assert_eq!(read_keys("/nothing/here".as_ref()), b"");
    assert!(!read_keys("/proc/self/exe".as_ref()).is_empty());
    assert!(read_keys("/proc/self/exe".as_ref()).len() <= 1 << 20);
}
