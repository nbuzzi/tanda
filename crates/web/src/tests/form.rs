//! Forms and cookies.
use crate::cookie::{parse_cookies, CookieError, SameSite, SetCookie};
use crate::form::{parse_form, percent_decode, FormError, MAX_FORM_PAIRS};

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn percent_decoding() {
    assert_eq!(percent_decode(b"a%20b%2Fc%2fd+e", false), Ok(b"a b/c/d+e".to_vec()));
    assert_eq!(percent_decode(b"a+b%2B", true), Ok(b"a b+".to_vec()));
    assert_eq!(percent_decode(b"", true), Ok(vec![]));
    assert_eq!(percent_decode(b"%00%ff", false), Ok(vec![0, 255]));
    assert_eq!(percent_decode("ñ".as_bytes(), false), Ok("ñ".as_bytes().to_vec()));
    for (bad, at) in [("%", 0), ("a%2", 1), ("ab%g0", 2), ("%0g", 0), ("%%20", 0), ("abc%", 3), ("%+1", 0)] {
        assert_eq!(percent_decode(bad.as_bytes(), true), Err(FormError::Escape(at)), "{bad}");
    }
}

#[test]
fn the_pairs_of_a_form() {
    let form = parse_form("name=Jos%C3%A9+P%C3%A9rez&city=C%C3%B3rdoba&empty=&flag&=odd&a=1&a=2&x=1%3D2%262".as_bytes()).unwrap();
    let expected = pairs(&[
        ("name", "José Pérez"),
        ("city", "Córdoba"),
        ("empty", ""),
        ("flag", ""),
        ("", "odd"),
        ("a", "1"),
        ("a", "2"),
        ("x", "1=2&2"),
    ]);
    assert_eq!(form, expected);
    assert_eq!(parse_form(b""), Ok(vec![]));
    assert_eq!(parse_form(b"&&a=1&&"), Ok(pairs(&[("a", "1")])));
    assert_eq!(parse_form(b"a=b=c"), Ok(pairs(&[("a", "b=c")])));
    assert_eq!(parse_form("ñ=ü".as_bytes()), Ok(pairs(&[("ñ", "ü")])));
    assert_eq!(parse_form(b"a=%00"), Ok(pairs(&[("a", "\0")])));
}

#[test]
fn forms_that_are_refused() {
    assert_eq!(parse_form(b"a=1&b=%zz"), Err(FormError::Escape(6)));
    assert_eq!(parse_form(b"a=1&b%2=2"), Err(FormError::Escape(5)));
    assert_eq!(parse_form(b"a=%ff"), Err(FormError::Utf8));
    assert_eq!(parse_form(b"\xff=1"), Err(FormError::Utf8));
    let many = |n: usize| "a=1&".repeat(n);
    assert_eq!(parse_form(many(MAX_FORM_PAIRS).as_bytes()).map(|p| p.len()), Ok(MAX_FORM_PAIRS));
    assert_eq!(parse_form(many(MAX_FORM_PAIRS + 1).as_bytes()), Err(FormError::TooMany));
    for error in [FormError::Escape(3), FormError::Utf8, FormError::TooMany] {
        assert!(!error.to_string().is_empty() && !error.to_string().contains('\n'));
    }
}

/// RFC 6265, 4.2.1.
#[test]
fn reading_cookies() {
    assert_eq!(parse_cookies("SID=31d4d96e407aad42; lang=en-US"), pairs(&[("SID", "31d4d96e407aad42"), ("lang", "en-US")]));
    assert_eq!(parse_cookies(""), vec![]);
    assert_eq!(parse_cookies("a=1"), pairs(&[("a", "1")]));
    assert_eq!(
        parse_cookies("a=1;b=2;  c=3 ; d=\"q\"; e=x=y; f="),
        pairs(&[("a", "1"), ("b", "2"), ("c", "3"), ("d", "q"), ("e", "x=y"), ("f", "")])
    );
    // What is not a pair with a name is passed over, and the rest is kept
    assert_eq!(parse_cookies("junk; =v; a=1;; b c=2; ok=ñ"), pairs(&[("a", "1"), ("ok", "ñ")]));
    assert_eq!(parse_cookies("a=1; a=2"), pairs(&[("a", "1"), ("a", "2")]));
}

/// RFC 6265, 4.1, with its examples.
#[test]
fn writing_set_cookie() {
    assert_eq!(SetCookie::new("SID", "31d4d96e407aad42").to_header().unwrap(), "SID=31d4d96e407aad42");
    let mut cookie = SetCookie::new("SID", "31d4d96e407aad42");
    cookie.path = Some("/".to_string());
    cookie.secure = true;
    cookie.http_only = true;
    assert_eq!(cookie.to_header().unwrap(), "SID=31d4d96e407aad42; Path=/; Secure; HttpOnly");
    let mut all = SetCookie::new("lang", "");
    all.path = Some("/app".to_string());
    all.domain = Some("example.com".to_string());
    all.max_age = Some(3600);
    all.expires = Some(1623233894);
    all.secure = true;
    all.same_site = Some(SameSite::None);
    assert_eq!(
        all.to_header().unwrap(),
        "lang=; Path=/app; Domain=example.com; Max-Age=3600; Expires=Wed, 09 Jun 2021 10:18:14 GMT; Secure; SameSite=None"
    );
    let mut gone = SetCookie::new("a", "b");
    gone.max_age = Some(-1);
    gone.same_site = Some(SameSite::Lax);
    assert_eq!(gone.to_header().unwrap(), "a=b; Max-Age=-1; SameSite=Lax");
    gone.same_site = Some(SameSite::Strict);
    assert!(gone.to_header().unwrap().ends_with("SameSite=Strict"));
}

#[test]
fn set_cookie_checks_every_part() {
    let bad = |change: fn(&mut SetCookie)| {
        let mut cookie = SetCookie::new("a", "b");
        change(&mut cookie);
        let error = cookie.to_header().unwrap_err();
        assert!(!error.to_string().is_empty() && !error.to_string().contains('\n'));
        error
    };
    for name in ["", "a b", "a=b", "a;b", "ñ", "a\r\n", "a,b", "(a)"] {
        assert_eq!(SetCookie::new(name, "v").to_header(), Err(CookieError::Name), "{name:?}");
    }
    for value in ["a b", "a;b", "a,b", "a\"b", "a\\b", "ñ", "a\r\nSet-Cookie: x=1", "a\0", "\x7f"] {
        assert_eq!(SetCookie::new("n", value).to_header(), Err(CookieError::Value), "{value:?}");
    }
    assert_eq!(bad(|c| c.path = Some("/a;b".to_string())), CookieError::Path);
    assert_eq!(bad(|c| c.path = Some("/a\r\n".to_string())), CookieError::Path);
    assert_eq!(bad(|c| c.path = Some("a".to_string())), CookieError::Path);
    assert_eq!(bad(|c| c.path = Some("/ñ".to_string())), CookieError::Path);
    for domain in ["", "a b", "a;b", "a..b", "-a.com", "a.com-", "ñ.com", "a/b", "a\n"] {
        let mut cookie = SetCookie::new("a", "b");
        cookie.domain = Some(domain.to_string());
        assert_eq!(cookie.to_header(), Err(CookieError::Domain), "{domain:?}");
    }
    // What a browser would drop without a word
    assert_eq!(bad(|c| c.same_site = Some(SameSite::None)), CookieError::NeedsSecure);
    let prefixed = |name: &'static str, change: fn(&mut SetCookie)| {
        let mut cookie = SetCookie::new(name, "b");
        change(&mut cookie);
        cookie.to_header()
    };
    assert_eq!(prefixed("__Secure-a", |_| {}), Err(CookieError::NeedsSecure));
    assert!(prefixed("__Secure-a", |c| c.secure = true).is_ok());
    assert_eq!(prefixed("__Host-a", |c| c.secure = true), Err(CookieError::HostPrefix));
    let host = |c: &mut SetCookie| {
        c.secure = true;
        c.path = Some("/".to_string());
    };
    assert!(prefixed("__Host-a", host).is_ok());
    let with_domain = |c: &mut SetCookie| {
        c.secure = true;
        c.path = Some("/".to_string());
        c.domain = Some("a.com".to_string());
    };
    assert_eq!(prefixed("__Host-a", with_domain), Err(CookieError::HostPrefix));
}

#[test]
fn a_cookie_goes_into_an_answer_and_comes_back() {
    let mut cookie = SetCookie::new("session", "abc123");
    cookie.http_only = true;
    let header = cookie.to_header().unwrap();
    let answer = crate::response::Response::new(200).with("Set-Cookie", &header).unwrap();
    let sent = answer.header("set-cookie").unwrap().split(';').next().unwrap();
    assert_eq!(parse_cookies(sent), pairs(&[("session", "abc123")]));
}
