//! table keys: each keysym and its character. table keymap SECONDS: wild keymaps and login files, for panics. table font: checks.
#![allow(dead_code)]
#[path = "../../../../crates/window/src/accents.rs"] mod accents;
#[path = "../../../../crates/window/src/font.rs"] mod font;
#[path = "../../../../crates/window/src/input.rs"] mod input;
#[path = "../../../../crates/window/src/keys.rs"] mod keys;
#[path = "../../../../crates/window/src/x11/wire.rs"] mod wire;
#[path = "../../../../crates/window/src/x11/auth.rs"] mod auth;
#[path = "../../../../crates/window/src/x11/keymap.rs"] mod keymap;
#[derive(Debug, Clone, PartialEq)]
pub enum Error { NoScreen(String), Limit(String), Lost(String) }
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a[0].as_str() {
        "keys" => (0..0x2_0000u32).chain(0x0100_0000..0x0100_3000).for_each(|s| if let Some(c) = keymap::character(s) { println!("{s:x} {:x}", c as u32) }),
        "keymap" => {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(a[1].parse().unwrap());
            let (mut r, mut n) = (x::Rng(5), 0u64);
            let signs = [0, 0x61, 0x41, 0xFE51, 0xFE57, 0xFE03, 0xFF7F, 0xFF7E, 0x20, 0xFF9C, 0xFFB1, u32::MAX, 0x0110_FFFF, 0x0100_D800, 0x1FF, 0x7F9, 0xFE60];
            while std::time::Instant::now() < end {
                let mut m = keymap::Keymap { first: r.next() as u8, each: r.below(256), signs: (0..r.below(600)).map(|_| if r.one_in(3) { r.next() as u32 } else { signs[r.below(17)] }).collect(), ..Default::default() };
                let lists: Vec<Vec<u8>> = (0..r.below(12)).map(|_| (0..r.below(9)).map(|_| r.next() as u8).collect()).collect();
                m.modifiers(lists.iter().map(|l| &l[..]));
                for _ in 0..200 { let _ = m.typed(r.next() as u8, r.next() as u16); }
                let file: Vec<u8> = (0..r.below(80)).map(|_| if r.one_in(2) { r.below(3) as u8 } else { r.next() as u8 }).collect();
                let _ = auth::login(&file, "h", r.next() as u16, [None, Some("127.0.0.1".parse().unwrap()), Some("::1".parse().unwrap()), Some("192.0.2.1".parse().unwrap())][r.below(4)]);
                let t: String = (0..r.below(9)).map(|_| b":.0/[]19-+x"[r.below(11)] as char).collect();
                let _ = auth::parse(&t);
                n += 1;
            }
            println!("{n} keymaps, 200 keys each, {n} login files, {n} DISPLAY texts: no panic");
        }
        // which key goes where: files of one entry or two, and the address of the server
        "cookie" => {
            let e = |f: u16, a: &[u8], s: &[u8]| { let mut v = f.to_be_bytes().to_vec(); for t in [a, b"0", b"MIT-MAGIC-COOKIE-1", s] { v.extend((t.len() as u16).to_be_bytes()); v.extend(t); } v };
            let files = [("local", e(256, b"pc", b"L")), ("local+any", [e(256, b"pc", b"L"), e(65535, b"", b"W")].concat()), ("two hosts", [e(256, b"other", b"O"), e(256, b"pc", b"L")].concat()), ("127.0.0.1", e(0, &[127, 0, 0, 1], b"4")), ("192.0.2.1", e(0, &[192, 0, 2, 1], b"F"))];
            for (n, f) in &files { for p in ["", "127.0.0.1", "::1", "192.0.2.1", "192.0.2.2"] { let got = auth::login(f, "pc", 0, p.parse().ok()).1; println!("file {n:10} server {:12} gets {:?}", if p.is_empty() { "socket" } else { p }, String::from_utf8_lossy(&got)); } }
        }
        _ => {
            let empty = font::rows('\u{4e2d}');
            for r in ' '..='~' { if r != ' ' && font::rows(r) == [0; 12] { println!("empty {r:?}") } }
            let missing: String = ('\u{a0}'..'\u{250}').filter(|c| font::rows(*c) == empty).collect();
            println!("boxes from U+A0 to U+24F: {missing}");
            let mut seen = std::collections::HashMap::<[u8; 12], Vec<char>>::new();
            (' '..'\u{250}').chain('\u{1e00}'..'\u{1f00}').filter(|c| !c.is_control() && font::rows(*c) != empty).for_each(|c| seen.entry(font::rows(c)).or_default().push(c));
            println!("same picture: {:?}", seen.values().filter(|v| v.len() > 1).collect::<Vec<_>>());
            for c in '\u{c0}'..'\u{250}' { if let Some((b, m)) = accents::split(c) { if accents::join(b, m) != Some(c) { println!("not back {c}") } } }
        }
    }
}
