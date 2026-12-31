//! Bodies of forms with files: what browsers send, the limits at the limit and one more, and what somebody hostile sends.
use crate::multipart::{boundary, parse, safe_name, safe_type, Limits};

const B: &str = "XyZ";

fn part(headers: &str, data: &[u8]) -> Vec<u8> {
    [format!("--{B}\r\n{headers}\r\n\r\n").as_bytes(), data, b"\r\n"].concat()
}

fn body(parts: &[Vec<u8>]) -> Vec<u8> {
    [parts.concat(), format!("--{B}--\r\n").into_bytes()].concat()
}

fn field(name: &str, value: &str) -> Vec<u8> {
    part(&format!("Content-Disposition: form-data; name=\"{name}\""), value.as_bytes())
}

fn file(name: &str, chosen: &str, data: &[u8]) -> Vec<u8> {
    part(&format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{chosen}\"\r\nContent-Type: image/png"), data)
}

fn refused(body: &[u8], limits: Limits) -> u16 {
    parse(body, B, &limits).expect_err("it has to be refused").status
}

#[test]
fn texts_and_files_in_their_order() {
    let data = [0, 255, b'\r', b'\n', b'-', b'-', b'X', 13, 10];
    let sent = body(&[field("title", "a\r\nb"), file("photo", "me.png", &data), file("photo", "", b""), field("empty", "")]);
    let parts = parse(&sent, B, &Limits::default()).unwrap();
    let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["title", "photo", "empty"]);
    assert_eq!((parts[0].data, parts[0].file.clone()), (&b"a\r\nb"[..], None));
    assert_eq!(parts[1].data, data);
    let found = parts[1].file.clone().unwrap();
    assert_eq!((found.name.as_str(), found.kind.as_str()), ("me.png", "image/png"));
    assert_eq!(parts[2].data, b"");
    assert!(parse(&body(&[]), B, &Limits::default()).unwrap().is_empty());
    // An epilogue says nothing.
    assert!(parse(b"--XyZ--\r\nanything", B, &Limits::default()).unwrap().is_empty());
}

#[test]
fn the_boundary_of_the_content_type() {
    assert_eq!(boundary("multipart/form-data; boundary=XyZ").unwrap(), "XyZ");
    assert_eq!(boundary("Multipart/Form-Data;charset=utf-8; BOUNDARY=\"a b'()\"").unwrap(), "a b'()");
    let long = format!("multipart/form-data; boundary={}", "a".repeat(71));
    for wrong in [
        "multipart/form-data",
        "multipart/form-data; boundary=",
        "multipart/form-data; boundary=\"a\" x",
        "multipart/form-data; boundary=\"a",
        "multipart/form-data; boundary=a; boundary=b",
        "multipart/form-data; boundary=\"a \"",
        "multipart/form-data; boundary=a@b",
        "multipart/mixed; boundary=a",
        long.as_str(),
    ] {
        assert_eq!(boundary(wrong).expect_err(wrong).status, 400, "{wrong}");
    }
}

#[test]
fn each_limit_at_the_limit_and_one_more() {
    let two = body(&[field("a", "1"), file("b", "", b"")]);
    let limits = |parts, file, header| Limits { parts, file, header };
    assert_eq!(parse(&two, B, &limits(2, 0, 8000)).unwrap().len(), 1);
    // A field without a file counts too.
    assert_eq!(refused(&two, limits(1, 0, 8000)), 413);
    let one = body(&[file("a", "x", b"12345")]);
    assert!(parse(&one, B, &limits(1, 5, 8000)).is_ok());
    assert_eq!(refused(&one, limits(1, 4, 8000)), 413);
    // A text is not a file.
    assert!(parse(&body(&[field("a", "12345")]), B, &limits(1, 0, 8000)).is_ok());
    let header = "Content-Disposition: form-data; name=\"a\"";
    let one = body(&[part(header, b"")]);
    assert!(parse(&one, B, &limits(1, 0, header.len() + 2)).is_ok());
    assert_eq!(refused(&one, limits(1, 0, header.len() + 1)), 413);
    // Many short lines are one header, too.
    let many = body(&[part(&format!("{header}\r\n{}", ["X: y"; 100].join("\r\n")), b"")]);
    assert_eq!(refused(&many, limits(1, 0, 300)), 413);
    // A header without an end is refused without being read through.
    let endless = [format!("--{B}\r\n").into_bytes(), vec![b'a'; 100_000]].concat();
    assert_eq!(refused(&endless, Limits::default()), 413);
}

#[test]
fn what_is_broken_is_answered_with_400() {
    let good = body(&[field("a", "1"), file("f", "x", b"data")]);
    // Cut anywhere before the last boundary is whole.
    for end in 0..good.len() - 2 {
        assert_eq!(refused(&good[..end], Limits::default()), 400, "cut at {end}");
    }
    let disposition = |value: &str| body(&[part(value, b"")]);
    for wrong in [
        b"".to_vec(),
        b"preamble\r\n--XyZ--".to_vec(),
        b"--XyZjunk\r\n\r\n--XyZ--".to_vec(),
        b"--XyZ\r\n\r\ndata\r\n--XyZ--".to_vec(),
        disposition("Content-Type: text/plain"),
        disposition("Content-Disposition: attachment; name=\"a\""),
        disposition("Content-Disposition: form-data"),
        disposition("Content-Disposition: form-data; name=\"a"),
        disposition("Content-Disposition: form-data; name=\"a\" b"),
        disposition("Content-Disposition: form-data; name"),
        disposition("Content-Disposition: form-data; name=\"a\"; name=\"b\""),
        disposition("Content-Disposition: form-data; name=a; filename=b; filename=c"),
        disposition("Content-Disposition: form-data; name=a; filename*=utf-8''x"),
        disposition("Content-Disposition: form-data; name=a\r\nContent-Disposition: form-data; name=a"),
        disposition("Content-Disposition: form-data; name=a\r\nContent-Type: a/b\r\nContent-Type: a/b"),
        disposition("Content-Disposition: form-data; name=a\r\nContent-Transfer-Encoding: base64"),
        disposition("Content-Disposition: form-data; name=a\nX: y"),
        disposition("Content-Disposition: form-data; name=a\r\n folded"),
        disposition("no colon"),
        disposition(&format!("Content-Disposition: form-data; name=a{}", "; x=1".repeat(20))),
        body(&[part("Content-Disposition: form-data; name=\"a\0\"", b"")]),
        [b"--XyZ\r\nContent-Disposition: form-data; name=\"\xff\"\r\n\r\n".as_slice(), b"\r\n--XyZ--"].concat(),
    ] {
        assert_eq!(refused(&wrong, Limits::default()), 400, "{:?}", String::from_utf8_lossy(&wrong));
    }
}

/// Common clients, such as that of .NET, say both. `filename` is the name, and `filename*` is not read.
#[test]
fn filename_with_filename_star_beside_it() {
    let sent = |more: &str| body(&[part(&format!("Content-Disposition: form-data; name=a; {more}"), b"data")]);
    for both in [
        "filename=a.txt; filename*=utf-8''b%2F..%22%3Bname%3Dz.exe",
        "filename*=UTF-8'en'b.exe; filename=\"a.txt\"",
        "filename=a.txt; FileName*=\"utf-8''b.exe\"",
    ] {
        let sent = sent(both);
        let parts = parse(&sent, B, &Limits::default()).expect(both);
        assert_eq!((parts.len(), parts[0].name.as_str(), parts[0].file.as_ref().unwrap().name.as_str()), (1, "a", "a.txt"), "{both}");
    }
    // Alone it is no name. And what is not written as RFC 8187 writes it could end elsewhere for another reader, so it is refused.
    for wrong in [
        "filename*=utf-8''b",
        "name*=utf-8''b; filename=a",
        "filename=a; filename*=utf-8''b; filename*=utf-8''c",
        "filename=a; filename*=utf-8''b\"; x=\"y",
        "filename=a; filename*=\"utf-8''b; name=z\"",
        "filename=a; filename*=utf-8''b c",
        "filename=a; filename*=utf-8''b\\",
        "filename*=utf-8''b; filename=a; filename=c",
        "filename=a; filename*=utf-8''b; name=z",
    ] {
        assert_eq!(refused(&sent(wrong), Limits::default()), 400, "{wrong}");
    }
}

/// Damage of good bodies, and noise from the signs that mean something: no panic, and what comes out stays inside the limits.
#[test]
fn damaged_and_random_bodies() {
    let good = body(&[field("a", "1"), file("f", "../x.png", b"\r\n--Xy"), field("é", "\r\n")]);
    let pieces: [&[u8]; 14] = [
        b"--XyZ",
        b"--",
        b"\r\n",
        b"\r",
        b"\n",
        b"Content-Disposition: ",
        b"form-data",
        b"; name=",
        b"; filename=",
        b"\"",
        b"\\",
        b";",
        b"=",
        &[0xff, 0],
    ];
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below.max(1) as u64) as usize
    };
    let limits = Limits { parts: 3, file: 64, header: 128 };
    for _ in 0..20_000 {
        let mut bytes = if next(2) == 0 { good.clone() } else { vec![] };
        for _ in 0..1 + next(12) {
            let at = next(bytes.len() + 1);
            match next(3) {
                0 if at < bytes.len() => drop(bytes.drain(at..(at + 1 + next(8)).min(bytes.len()))),
                _ => drop(bytes.splice(at..at, pieces[next(pieces.len())].iter().copied())),
            }
        }
        match parse(&bytes, B, &limits) {
            Ok(parts) => {
                assert!(parts.len() <= limits.parts);
                for part in parts {
                    if let Some(file) = part.file {
                        assert!(part.data.len() <= limits.file);
                        assert_eq!(safe_name(&file.name), file.name);
                    }
                }
            }
            Err(refusal) => assert!(matches!(refusal.status, 400 | 413), "{refusal:?}"),
        }
    }
}

/// Near misses of the boundary, many times: one pass over them.
#[test]
fn a_long_body_of_near_misses_is_read_once() {
    let long = "a".repeat(70);
    let near = format!("\r\n--{}b", &long[..69]).into_bytes().repeat(100_000);
    let sent =
        [format!("--{long}\r\nContent-Disposition: form-data; name=a\r\n\r\n").as_bytes(), &near, format!("\r\n--{long}--").as_bytes()]
            .concat();
    let parts = parse(&sent, &long, &Limits::default()).unwrap();
    assert_eq!(parts[0].data.len(), near.len());
}

#[test]
fn the_name_of_a_file_is_one_harmless_name() {
    for (sent, safe) in [
        ("photo.png", "photo.png"),
        ("año 2.txt", "año 2.txt"),
        ("../../etc/passwd", "passwd"),
        ("..\\..\\windows\\win.ini", "win.ini"),
        ("C:\\Users\\a\\b.txt", "b.txt"),
        ("C:b.txt", "C_b.txt"),
        ("/absolute", "absolute"),
        ("file.txt:stream", "file.txt_stream"),
        ("..", "upload"),
        (".", "upload"),
        ("", "upload"),
        ("a/", "upload"),
        (".env", "env"),
        (" .. hidden. . ", "hidden"),
        ("a\0b\r\nc\u{1b}.txt", "abc.txt"),
        ("gpj\u{202e}.exe", "gpj.exe"),
        ("\u{feff}..\u{200b}", "upload"),
        ("a<b>c:\"d|e?f*g", "a_b_c__d_e_f_g"),
        ("-rf", "_rf"),
        ("CON", "_CON"),
        ("nul.tar.gz", "_nul.tar.gz"),
        ("Com7 .txt", "_Com7 .txt"),
        ("lpt¹", "_lpt¹"),
        ("COM10", "COM10"),
        ("console", "console"),
    ] {
        assert_eq!(safe_name(sent), safe, "{sent:?}");
    }
    let long = safe_name(&format!("{}.jpeg", "é".repeat(500)));
    assert!(long.len() <= 200 && long.ends_with("é.jpeg"), "{long}");
    let long = safe_name(&"x".repeat(5000));
    assert_eq!(long.len(), 200);
    assert!(safe_name(&format!("{}. .more", "x".repeat(199))).ends_with(".more"));
    // The `_` in front of the name of a device is within the 200 bytes, too.
    let long = safe_name(&format!("nul.{}", "x".repeat(300)));
    assert!(long.len() == 200 && long.starts_with("_nul.x"), "{} {long}", long.len());
    assert_eq!(safe_name(&long), long);
}

#[test]
fn the_kind_of_a_file_is_a_type_or_bytes() {
    assert_eq!(safe_type("Image/PNG"), "image/png");
    assert_eq!(safe_type("text/plain; charset=latin1"), "text/plain");
    for wrong in ["", "png", "a/", "/b", "a/b/c", "a b/c", "text/html\r\nX: y", &format!("a/{}", "b".repeat(200))] {
        assert_eq!(safe_type(wrong), "application/octet-stream", "{wrong:?}");
    }
}
