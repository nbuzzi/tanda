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
    assert!(random(0).unwrap().is_empty());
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

mod tokens {
    use crate::token::{check, check_public, key_name, sign, Expect, No};
    use aws_lc_rs::encoding::AsDer;
    use aws_lc_rs::rsa::KeySize;
    use aws_lc_rs::signature::{self, KeyPair};
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    use jsonwebtoken::{Algorithm, EncodingKey, Header};
    use serde_json::{json, Value};

    const KEY: &str = "0123456789abcdef0123456789abcdef";
    const NEXT: &str = "fedcba9876543210fedcba9876543210";
    const HERE: Expect = Expect { issuer: "me", audience: "api", now: 1000 };

    fn mine(claims: Value) -> String {
        sign(claims.as_object().unwrap().clone(), KEY, 900, 1000).unwrap()
    }
    fn b64(bytes: impl AsRef<[u8]>) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }
    fn why(result: Result<Value, No>) -> String {
        result.unwrap_err().to_string()
    }
    /// A token that somebody made by hand
    fn forge(header: Value, claims: Value, sign: impl Fn(&[u8]) -> Vec<u8>) -> String {
        let start = format!("{}.{}", b64(header.to_string()), b64(claims.to_string()));
        format!("{start}.{}", b64(sign(start.as_bytes())))
    }
    fn hs(message: &[u8]) -> Vec<u8> {
        crate::hmac_sha256(KEY.as_bytes(), message)
    }

    #[test]
    fn a_token_comes_back_as_it_was() {
        let token = mine(json!({"iss": "me", "aud": "api", "sub": "7", "roles": ["admin"]}));
        let claims = check(&token, &[KEY], HERE).unwrap();
        assert_eq!(claims, json!({"iss": "me", "aud": "api", "sub": "7", "roles": ["admin"], "iat": 1000, "exp": 1900}));
        // The next key is in front, and the one before still counts.
        assert!(check(&token, &[NEXT, KEY], HERE).is_ok());
        assert_eq!(check(&token, &[NEXT], HERE), Err(No::UnknownKey));
        assert_eq!(check(&token, &[], HERE), Err(No::UnknownKey));
    }

    #[test]
    fn a_token_has_a_beginning_and_an_end() {
        let token = mine(json!({"iss": "me", "aud": "api"}));
        let at = |now| check(&token, &[KEY], Expect { now, ..HERE });
        assert!(at(1900).is_ok() && at(1929).is_ok());
        assert_eq!(why(at(1930)), "the token is over");
        assert!(at(970).is_ok());
        assert_eq!(why(at(969)), "the token does not count yet");
    }

    #[test]
    fn only_for_here_and_only_from_who_it_should_be() {
        let token = mine(json!({"iss": "me", "aud": "api"}));
        assert_eq!(why(check(&token, &[KEY], Expect { issuer: "you", ..HERE })), "the token is from another issuer");
        assert_eq!(why(check(&token, &[KEY], Expect { audience: "app", ..HERE })), "the token is for somebody else");
        assert!(why(check(&token, &[KEY], Expect { issuer: "", ..HERE })).contains("empty"));
        for claims in [json!({"aud": "api"}), json!({"iss": "me"}), json!({"iss": "", "aud": "api"}), json!({"iss": 1, "aud": "api"})] {
            assert!(sign(claims.as_object().unwrap().clone(), KEY, 1, 1).is_err(), "{claims}");
        }
        let ends = json!({"iss": "me", "aud": "api", "exp": 9});
        assert!(sign(ends.as_object().unwrap().clone(), KEY, 1, 1).unwrap_err().0.contains("exp comes from the clock"));
        assert!(sign(Default::default(), "short", 1, 1).unwrap_err().0.contains("32 characters"));
    }

    /// A claim of another kind was taken as one that is not there, in a library that many use (CVE-2026-25537).
    #[test]
    fn a_claim_of_another_kind_is_refused() {
        let good = json!({"iss": "me", "aud": "api", "exp": 2000});
        let with = |name: &str, value: Value| {
            let mut claims = good.clone();
            claims[name] = value;
            check(&forge(json!({"alg": "HS256"}), claims, hs), &[KEY], HERE)
        };
        assert!(with("sub", json!("x")).is_ok());
        for (name, value) in [
            ("exp", json!("2000")),
            ("exp", json!(null)),
            ("exp", json!([2000])),
            ("exp", json!(-1)),
            ("nbf", json!("soon")),
            ("nbf", json!(null)),
            ("iat", json!({})),
            ("iss", json!(["me"])),
            ("aud", json!({"api": 1})),
            ("aud", json!([["api"]])),
            ("aud", json!([])),
        ] {
            assert!(with(name, value.clone()).is_err(), "{name} {value}");
        }
        assert!(with("aud", json!(["other", "api"])).is_ok());
        assert!(with("exp", json!(1500.5)).is_ok());
        let endless = forge(json!({"alg": "HS256"}), json!({"iss": "me", "aud": "api"}), hs);
        assert_eq!(why(check(&endless, &[KEY], HERE)), "the token has no end");
    }

    #[test]
    fn what_a_token_says_about_itself_decides_nothing() {
        let claims = json!({"iss": "me", "aud": "api", "exp": 2000});
        let none = |alg: &str| format!("{}.{}.", b64(json!({"alg": alg}).to_string()), b64(claims.to_string()));
        for alg in ["none", "None", "NONE", "nOnE", ""] {
            assert!(check(&none(alg), &[KEY], HERE).is_err(), "{alg}");
        }
        let good = forge(json!({"alg": "HS256"}), claims.clone(), hs);
        assert!(check(&good, &[KEY], HERE).is_ok());
        // A right token in every way but one
        let (start, signature) = good.rsplit_once('.').unwrap();
        for bad in [
            format!("{start}."),
            start.to_string(),
            format!("{good}."),
            format!("{good}.x"),
            format!(" {good}"),
            format!("{good}="),
            format!("{start}.{}", &signature[1..]),
            format!("{start}.{}", b64([0; 32])),
            String::new(),
            "..".into(),
            "a".repeat(20_000),
        ] {
            assert!(check(&bad, &[KEY], HERE).is_err(), "{bad}");
        }
        for header in [
            json!({"alg": "HS512"}),
            json!({"alg": "HS256", "crit": ["x"], "x": 1}),
            json!({"alg": "HS256", "crit": ["b64"], "b64": false}),
            json!({"alg": "HS256", "kid": "../../dev/null"}),
            json!({"typ": "JWT"}),
        ] {
            assert!(check(&forge(header.clone(), claims.clone(), hs), &[KEY], HERE).is_err(), "{header}");
        }
        // It brings the key that it wants to be checked with.
        let own = crate::hmac_sha256(NEXT.as_bytes(), b"");
        let header = json!({"alg": "HS256", "jwk": {"kty": "oct", "k": b64(NEXT)}, "jku": "https://evil.example/keys"});
        assert!(!own.is_empty() && check(&forge(header, claims, |m| crate::hmac_sha256(NEXT.as_bytes(), m)), &[KEY], HERE).is_err());
        assert_eq!(key_name(KEY).len(), 16);
    }

    struct Issuer {
        rsa: signature::RsaKeyPair,
        rsa_jwk: Value,
        ec: signature::EcdsaKeyPair,
        ec_jwk: Value,
        ed: signature::Ed25519KeyPair,
        ed_jwk: Value,
    }

    fn issuer() -> Issuer {
        let rsa = signature::RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        let public = rsa.public_key();
        let (n, e) = (public.modulus().big_endian_without_leading_zero(), public.exponent().big_endian_without_leading_zero());
        let rsa_jwk = json!({"kty": "RSA", "kid": "r1", "use": "sig", "alg": "RS256", "n": b64(n), "e": b64(e)});
        let ec = signature::EcdsaKeyPair::generate(&signature::ECDSA_P256_SHA256_FIXED_SIGNING).unwrap();
        let point = ec.public_key().as_ref();
        let ec_jwk = json!({"kty": "EC", "crv": "P-256", "kid": "e1", "x": b64(&point[1..33]), "y": b64(&point[33..])});
        let ed = signature::Ed25519KeyPair::generate().unwrap();
        let ed_jwk = json!({"kty": "OKP", "crv": "Ed25519", "kid": "d1", "x": b64(ed.public_key())});
        Issuer { rsa, rsa_jwk, ec, ec_jwk, ed, ed_jwk }
    }

    #[test]
    fn tokens_of_somebody_else_by_their_public_keys() {
        let them = issuer();
        let random = aws_lc_rs::rand::SystemRandom::new();
        let keys = json!({"keys": [{"kty": "strange"}, 7, them.rsa_jwk, them.ec_jwk, them.ed_jwk]}).to_string();
        let claims = json!({"iss": "me", "aud": "api", "exp": 2000, "sub": "7"});
        let rsa = |message: &[u8]| {
            let mut out = vec![0; them.rsa.public_modulus_len()];
            them.rsa.sign(&signature::RSA_PKCS1_SHA256, &random, message, &mut out).unwrap();
            out
        };
        let ec = |message: &[u8]| them.ec.sign(&random, message).unwrap().as_ref().to_vec();
        let ed = |message: &[u8]| them.ed.sign(message).as_ref().to_vec();
        let rs = forge(json!({"alg": "RS256", "kid": "r1"}), claims.clone(), rsa);
        assert_eq!(check_public(&rs, &keys, HERE).unwrap()["sub"], "7");
        assert!(check_public(&forge(json!({"alg": "ES256", "kid": "e1"}), claims.clone(), ec), &keys, HERE).is_ok());
        assert!(check_public(&forge(json!({"alg": "EdDSA", "kid": "d1"}), claims.clone(), ed), &keys, HERE).is_ok());
        // The other two of the standard that issuers use
        let big = signature::EcdsaKeyPair::generate(&signature::ECDSA_P384_SHA384_FIXED_SIGNING).unwrap();
        let point = big.public_key().as_ref();
        let mut pss = them.rsa_jwk.clone();
        (pss["alg"], pss["kid"]) = ("PS256".into(), "p1".into());
        let more =
            json!({"keys": [pss, {"kty": "EC", "crv": "P-384", "kid": "e3", "x": b64(&point[1..49]), "y": b64(&point[49..])}]}).to_string();
        let ps = |message: &[u8]| {
            let mut out = vec![0; them.rsa.public_modulus_len()];
            them.rsa.sign(&signature::RSA_PSS_SHA256, &random, message, &mut out).unwrap();
            out
        };
        let es = |message: &[u8]| big.sign(&random, message).unwrap().as_ref().to_vec();
        assert!(check_public(&forge(json!({"alg": "PS256", "kid": "p1"}), claims.clone(), ps), &more, HERE).is_ok());
        assert!(check_public(&forge(json!({"alg": "ES384", "kid": "e3"}), claims.clone(), es), &more, HERE).is_ok());
        assert!(check_public(&forge(json!({"alg": "RS256", "kid": "p1"}), claims.clone(), rsa), &more, HERE).is_err());
        // Without a name each key that goes with it is tried.
        assert!(check_public(&forge(json!({"alg": "RS256"}), claims.clone(), rsa), &keys, HERE).is_ok());
        assert_eq!(check_public(&forge(json!({"alg": "RS256", "kid": "r2"}), claims.clone(), rsa), &keys, HERE), Err(No::UnknownKey));
        // The key says RS256, so nothing else goes, and a name of a key does not bring another algorithm.
        assert!(check_public(&forge(json!({"alg": "RS512", "kid": "r1"}), claims.clone(), rsa), &keys, HERE).is_err());
        assert!(check_public(&forge(json!({"alg": "ES256", "kid": "r1"}), claims.clone(), ec), &keys, HERE).is_err());
        let mut changed: Vec<&str> = rs.split('.').collect();
        let other = b64(json!({"iss": "me", "aud": "api", "exp": 2000, "sub": "8"}).to_string());
        changed[1] = &other;
        assert_eq!(why(check_public(&changed.join("."), &keys, HERE)), "the signature is wrong");
        for bad in ["", "{}", "[]", "{\"keys\": 1}"] {
            assert!(check_public(&rs, bad, HERE).is_err(), "{bad}");
        }
        assert_eq!(check_public(&rs, "{\"keys\": []}", HERE), Err(No::UnknownKey));
    }

    /// The oldest trick: the public key, which everybody has, as the shared secret of HS256.
    #[test]
    fn a_public_key_is_no_shared_secret() {
        let them = issuer();
        let claims = json!({"iss": "me", "aud": "api", "exp": 2000});
        let der = them.rsa.public_key().as_der().unwrap();
        for secret in [der.as_ref().to_vec(), them.rsa_jwk["n"].as_str().unwrap().into(), them.rsa_jwk.to_string().into_bytes()] {
            for header in [json!({"alg": "HS256", "kid": "r1"}), json!({"alg": "HS256"})] {
                let token = forge(header, claims.clone(), |message| crate::hmac_sha256(&secret, message));
                assert!(check_public(&token, &json!({"keys": [them.rsa_jwk]}).to_string(), HERE).is_err());
            }
        }
        // Neither is a shared key that stands in the public list by mistake.
        let oct = json!({"keys": [{"kty": "oct", "kid": "o", "k": b64(KEY)}]}).to_string();
        let header = Header { kid: Some("o".into()), ..Header::new(Algorithm::HS256) };
        let token = jsonwebtoken::encode(&header, &claims, &EncodingKey::from_secret(KEY.as_bytes()).unwrap()).unwrap();
        assert_eq!(check_public(&token, &oct, HERE), Err(No::UnknownKey));
        // A key for encryption signs nothing.
        let mut enc = them.rsa_jwk.clone();
        enc["use"] = "enc".into();
        let rs = forge(json!({"alg": "RS256", "kid": "r1"}), claims, |_| vec![0; 256]);
        assert_eq!(check_public(&rs, &json!({"keys": [enc]}).to_string(), HERE), Err(No::UnknownKey));
    }

    /// Random damage never gets through, and never stops the program.
    #[test]
    fn damaged_tokens_never_count() {
        let good = mine(json!({"iss": "me", "aud": "api", "sub": "7"}));
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |most: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % most as u64) as usize
        };
        let claims = check(&good, &[KEY], HERE).unwrap();
        for _ in 0..20_000 {
            let mut bytes = good.clone().into_bytes();
            for _ in 0..=next(3) {
                let at = next(bytes.len());
                match next(3) {
                    0 => bytes[at] = b".-_=AZaz09 \n{\"\0"[next(15)],
                    1 => drop(bytes.remove(at)),
                    _ => bytes.insert(at, 33 + next(90) as u8),
                }
            }
            let token = String::from_utf8(bytes).unwrap();
            if let Ok(found) = check(&token, &[KEY], HERE) {
                assert!(token == good && found == claims, "{token}");
            }
        }
    }
}

/// RFC 7636, appendix B
#[test]
fn a_challenge_is_the_one_of_the_standard() {
    assert_eq!(crate::challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
}

mod refresh {
    use crate::{Refresh, LONGEST};

    #[test]
    fn each_token_works_once() {
        let mut all = Refresh::default();
        let first = all.start("ana", 100, 0).unwrap();
        let (second, data) = all.next(&first, 50).unwrap().unwrap();
        assert_eq!(data, "ana");
        let (third, _) = all.next(&second, 149).unwrap().unwrap();
        assert!(first != second && second != third);
        assert_eq!(all.next(&third, 249).unwrap(), None, "over");
        assert_eq!(all.sizes(), (0, 0));
        assert_eq!(all.next("made up", 0).unwrap(), None);
    }

    #[test]
    fn a_stolen_token_ends_the_sign_in() {
        let mut all = Refresh::default();
        let other = all.start("eva", 1000, 0).unwrap();
        let first = all.start("ana", 1000, 0).unwrap();
        let (second, _) = all.next(&first, 1).unwrap().unwrap();
        // The same app twice at the same moment: refused, and nothing ends.
        assert_eq!(all.next(&first, 5).unwrap(), None);
        let (third, _) = all.next(&second, 6).unwrap().unwrap();
        // Later, or one from further back, it is a copy.
        assert_eq!(all.next(&first, 7).unwrap(), None);
        assert_eq!(all.next(&third, 8).unwrap(), None);
        assert!(all.next(&other, 9).unwrap().is_some());

        let first = all.start("ana", 1000, 0).unwrap();
        let (second, _) = all.next(&first, 100).unwrap().unwrap();
        assert_eq!(all.next(&first, 110).unwrap(), None);
        assert_eq!(all.next(&second, 110).unwrap(), None);
    }

    #[test]
    fn it_ends_when_it_is_told_and_after_the_longest_time() {
        let mut all = Refresh::default();
        let first = all.start("ana", 1000, 0).unwrap();
        let (second, _) = all.next(&first, 1).unwrap().unwrap();
        assert!(all.end(&first) && !all.end(&second));
        let mut token = all.start("ana", LONGEST, 0).unwrap();
        for day in 1..30 {
            token = all.next(&token, day * 86400).unwrap().unwrap().0;
        }
        assert_eq!(all.next(&token, LONGEST).unwrap(), None);
    }

    #[test]
    fn there_is_an_end_to_what_is_kept() {
        let mut all = Refresh::with_most(50);
        for i in 0..500 {
            all.start(i, 1000, i).unwrap();
        }
        assert!(all.sizes().0 <= 50);
        let mut token = all.start(0, 1000, 500).unwrap();
        let before = all.sizes().1;
        for i in 0..500 {
            token = all.next(&token, 500 + i).unwrap().unwrap().0;
        }
        assert!(all.sizes().1 <= before + 70);
    }
}
