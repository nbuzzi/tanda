use super::*;
use std::collections::HashSet;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn tokens_are_long_and_never_the_same() {
    let all: HashSet<String> = (0..1000).map(|_| token().unwrap()).collect();
    assert_eq!(all.len(), 1000);
    assert!(all.iter().all(|t| t.len() == 43 && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')));
    assert_eq!(random(0).unwrap(), []);
    assert_eq!(random(100).unwrap().len(), 100);
}

/// RFC 4231, cases 1, 2 and 6
#[test]
fn hmac_is_that_of_the_rfc() {
    let six = "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54";
    assert_eq!(hex(&hmac_sha256(&[0x0b; 20], b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
    let two = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
    assert_eq!(hex(&two), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    assert_eq!(hex(&hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")), six);
}

#[test]
fn compares_whole_secrets() {
    assert!(same(b"", b"") && same(b"abc", b"abc"));
    assert!(!same(b"abc", b"abd") && !same(b"abc", b"ab") && !same(b"abc", b"") && !same(b"abc", b"abc\0"));
}

#[test]
fn a_password_fits_only_its_hash() {
    let kept = hash_password("correct horse ñ").unwrap();
    assert!(kept.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{kept}");
    assert_ne!(kept, hash_password("correct horse ñ").unwrap());
    assert_eq!(check_password("correct horse ñ", &kept), Ok(true));
    assert_eq!(check_password("correct horse n", &kept), Ok(false));
    assert_eq!(check_password("", &kept), Ok(false));
}

#[test]
fn a_password_has_a_length() {
    assert!(hash_password("").is_err());
    assert!(hash_password(&"a".repeat(MAX_PASSWORD + 1)).is_err());
    let long = "a".repeat(MAX_PASSWORD);
    let kept = hash_password(&long).unwrap();
    assert_eq!(check_password(&long, &kept), Ok(true));
    // What is cut off counts too.
    assert_eq!(check_password(&format!("{long}b"), &kept), Ok(false));
}

#[test]
fn nobody_has_no_password() {
    assert_eq!(check_password("", ""), Ok(false));
    assert_eq!(check_password("anything", ""), Ok(false));
}

#[test]
fn other_texts_are_no_hash() {
    for kept in
        ["secret", "$2b$12$abcdefghijklmnopqrstuv", "$argon2i$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$aGFzaGhhc2hoYXNoaGFzaA", "$argon2id$"]
    {
        assert!(check_password("a", kept).is_err(), "{kept}");
    }
    // Somebody who can write a hash must not be able to stop the server with it.
    let costly = "$argon2id$v=19$m=4194304,t=2,p=1$c2FsdHNhbHRzYWx0c2FsdA$aGFzaGhhc2hoYXNoaGFzaGhhc2hoYXNoaGFzaGhhc2g";
    assert!(check_password("a", costly).unwrap_err().0.contains("more work"));
}

/// The vector of the reference implementation of Argon2, test.c: version 0x13, id, t=2, m=2^16, p=1
#[test]
fn reads_a_hash_that_another_program_made() {
    let kept = "$argon2id$v=19$m=65536,t=2,p=1$c29tZXNhbHQ$CTFhFdXPJO1aFaMaO6Mm5c8y7cJHAph8ArZWb2GRPPc";
    assert_eq!(check_password("password", kept), Ok(true));
    assert_eq!(check_password("Password", kept), Ok(false));
}

#[test]
fn a_session_ends_without_use_and_after_its_longest_time() {
    let mut all = Sessions::default();
    let token = all.start(None, "ana", 100, 1000).unwrap();
    assert_eq!(all.get(&token, 1099), Some("ana"));
    // The use before counts.
    assert_eq!(all.get(&token, 1198), Some("ana"));
    assert_eq!(all.get(&token, 1298), None);
    assert_eq!(all.get(&token, 1298), None);
    assert_eq!(all.len(), 0);

    let token = all.start(None, "ana", LONGEST * 2, 0).unwrap();
    assert_eq!(all.get(&token, LONGEST - 1), Some("ana"));
    assert_eq!(all.get(&token, LONGEST), None);
}

#[test]
fn a_session_never_gets_the_token_that_a_visitor_brought() {
    let mut all = Sessions::default();
    let new = all.start(Some("prepared-by-somebody-else"), "ana", 100, 0).unwrap();
    assert_ne!(new, "prepared-by-somebody-else");
    assert_eq!(all.get("prepared-by-somebody-else", 1), None);
    // Signing in again ends the session before.
    let next = all.start(Some(&new), "ana", 100, 1).unwrap();
    assert_eq!((all.get(&new, 1), all.get(&next, 1)), (None, Some("ana")));
    assert!(all.end(&next) && !all.end(&next));
    assert_eq!(all.get(&next, 1), None);
}

#[test]
fn there_is_an_end_to_how_many_sessions_are_kept() {
    let mut all = Sessions::with_most(100);
    let first = all.start(None, 0, 1000, 0).unwrap();
    let mut last = String::new();
    for i in 1..1000 {
        last = all.start(None, i, 1000, i).unwrap();
        assert!(all.len() <= 100);
    }
    assert_eq!((all.get(&first, 999), all.get(&last, 999)), (None, Some(999)));
    // All were used at the same moment: then some of them go, and not all.
    let mut all = Sessions::with_most(100);
    (0..101).for_each(|i| drop(all.start(None, i, 1000, 7).unwrap()));
    assert!((80..=100).contains(&all.len()), "{}", all.len());
}

#[test]
fn a_limit_fills_up_again() {
    let mut limits = Limits::default();
    assert_eq!((0..5).map(|_| limits.take("ana", 3, 60.0, 0.0)).collect::<Vec<_>>(), [true, true, true, false, false]);
    assert!(limits.take("eva", 3, 60.0, 0.0));
    assert!(!limits.take("ana", 3, 60.0, 19.0));
    assert!(limits.take("ana", 3, 60.0, 20.5));
    assert!(!limits.take("ana", 3, 60.0, 20.5));
    assert_eq!((0..5).filter(|_| limits.take("ana", 3, 60.0, 500.0)).count(), 3);
}

#[test]
fn many_keys_do_not_open_a_limit() {
    let mut limits = Limits::with_most(10);
    assert!(limits.take("ana", 1, 60.0, 0.0));
    for i in 0..100 {
        limits.take(&format!("key {i}"), 1, 60.0, 1.0);
    }
    assert!(!limits.take("ana", 1, 60.0, 2.0));
    // Later there is room again.
    assert!(limits.take("new", 1, 60.0, 100.0));
}
