//! Tokens of another service, whose keys come from a small server in the test.
use super::web::{reply, serve};
use super::*;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use base64::{prelude::BASE64_URL_SAFE_NO_PAD, Engine};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// A key of the issuer: its public half as it stands in the list, and a token that it signed. Each test makes its own.
fn key(kid: &str) -> (String, String) {
    let text = |bytes: &[u8]| BASE64_URL_SAFE_NO_PAD.encode(bytes);
    let pair = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).unwrap();
    let point = pair.public_key().as_ref();
    let public = serde_json::json!({"kty": "EC", "crv": "P-256", "kid": kid, "x": text(&point[1..33]), "y": text(&point[33..])});
    let claims = serde_json::json!({"iss": "https://issuer.example", "aud": "shop", "sub": "ana", "exp": crate::secure::now() + 3600});
    let head = serde_json::json!({"alg": "ES256", "kid": kid});
    let signed = format!("{}.{}", text(head.to_string().as_bytes()), text(claims.to_string().as_bytes()));
    let signature = pair.sign(&SystemRandom::new(), signed.as_bytes()).unwrap();
    (public.to_string(), format!("{signed}.{}", text(signature.as_ref())))
}

fn from(p: &Project, token: &str, url: &str, aud: &str) -> Result<Value, Error> {
    p.host.call("jwt_from", &[Value::str(token), Value::str(url), Value::str("https://issuer.example"), Value::str(aud)], &[])
}

fn why(answer: Result<Value, Error>) -> String {
    let Ok(Value::Err(why)) = answer else { panic!("{answer:?}") };
    string(&why)
}

/// As if the keys had come so many seconds earlier than they did
fn later(p: &Project, seconds: u64) {
    for keys in crate::lock(&p.host.visitors.issuers).values_mut() {
        keys.earlier(seconds);
    }
}

#[test]
fn keys_of_an_issuer_are_kept_and_change() {
    let ((key_a, token_a), (key_b, token_b)) = (key("a"), key("b"));
    let (asked, keys) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Some(key_a))));
    let (count, now) = (asked.clone(), keys.clone());
    let port = serve(move |line, _, _| {
        assert_eq!(line, "GET /jwks HTTP/1.1");
        count.fetch_add(1, Ordering::SeqCst);
        match &*now.lock().unwrap() {
            Some(keys) => reply("200 OK", "", &format!("{{\"keys\":[{keys}]}}")),
            None => reply("503 Service Unavailable", "", ""),
        }
    });
    let p = Project::new(&[]);
    let url = format!("http://127.0.0.1:{port}/jwks");
    let times = || asked.load(Ordering::SeqCst);

    let Ok(Value::Ok(claims)) = from(&p, &token_a, &url, "shop") else { panic!() };
    let Value::Map(claims) = &*claims else { panic!() };
    assert_eq!(string(&claims[&tanda_core::value::Key(Value::str("sub"))]), "ana");
    assert_eq!(why(from(&p, &token_a, &url, "bank")), "the token is for somebody else");
    // A key that is not known does not make the server ask again and again.
    for _ in 0..5 {
        assert_eq!(why(from(&p, &token_b, &url, "shop")), "the token was signed with a key that is not known");
    }
    assert_eq!(times(), 1);

    // The issuer changes its key. The first token with it brings the new list.
    *keys.lock().unwrap() = Some(key_b);
    later(&p, 61);
    assert!(matches!(from(&p, &token_a, &url, "shop"), Ok(Value::Ok(_))));
    assert_eq!(times(), 1);
    assert!(matches!(from(&p, &token_b, &url, "shop"), Ok(Value::Ok(_))));
    assert_eq!(why(from(&p, &token_a, &url, "shop")), "the token was signed with a key that is not known");
    assert_eq!(times(), 2);

    // It is away: its last keys count, and it is asked once a minute. After a day they do not.
    *keys.lock().unwrap() = None;
    later(&p, 700);
    for _ in 0..3 {
        assert!(matches!(from(&p, &token_b, &url, "shop"), Ok(Value::Ok(_))));
    }
    assert_eq!(times(), 3);
    later(&p, 24 * 3600);
    assert_eq!(from(&p, &token_b, &url, "shop").unwrap_err().code, "R013");
}

#[test]
fn keys_come_only_from_where_the_program_may_go_and_nobody_can_change_them() {
    let (_, token) = key("a");
    let p = Project::new(&[]);
    let error = from(&p, &token, "http://issuer.example/jwks", "shop").unwrap_err();
    assert!(error.code == "R001" && error.msg.contains("not https"), "{error:?}");
    assert_eq!(from(&p, &token, "https://issuer.example/jwks", "").unwrap_err().code, "R001");
    let p = Project::with(&[], |o| o.net = Allow::These(vec!["example.com".into()]));
    assert_eq!(from(&p, &token, "https://issuer.example/jwks", "shop").unwrap_err().code, "R011");
}

#[test]
fn claims_are_data() {
    let p = Project::new(&[]);
    let key = Value::str("k".repeat(32));
    let map = |pairs: Vec<(&str, Value)>| {
        Value::Map(Arc::new(pairs.into_iter().map(|(k, v)| (tanda_core::value::Key(Value::str(k)), v)).collect()))
    };
    let base = || vec![("iss", Value::str("me")), ("aud", Value::str("api"))];
    let sign = |claims: Value, key: &Value, seconds: i64| p.host.call("jwt_sign", &[claims, key.clone(), Value::Int(seconds)], &[]);
    let check =
        |token: Value, keys: Vec<Value>| p.host.call("jwt_check", &[token, Value::list(keys), Value::str("me"), Value::str("api")], &[]);

    let mut all = base();
    all.extend([
        ("n", Value::Int(-3)),
        ("x", Value::Float(0.5)),
        ("no", Value::None),
        ("yes", Value::some(Value::Bool(true))),
        ("l", Value::list(vec![Value::Null])),
    ]);
    let token = sign(map(all), &key, 60).unwrap();
    let Ok(Value::Ok(claims)) = check(token.clone(), vec![Value::str("o".repeat(32)), key.clone()]) else { panic!() };
    let shown = format!("{claims:?}");
    for part in ["-3", "0.5", "true", "[null]"] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    assert!(!shown.contains("\"no\""), "{shown}");

    // What is wrong with the program is an error, and not a reason to refuse a visitor.
    let code = |result: Result<Value, Error>| result.unwrap_err().code;
    assert_eq!(code(check(token.clone(), vec![])), "R001");
    assert_eq!(code(check(token, vec![key.clone(), Value::str("short")])), "R001");
    assert_eq!(code(sign(map(base()), &Value::str("short"), 60)), "R001");
    assert_eq!(code(sign(map(base()), &key, 0)), "R001");
    assert_eq!(code(sign(map(vec![("iss", Value::str("me"))]), &key, 60)), "R001");
    assert_eq!(code(sign(Value::str("text"), &key, 60)), "R001");
}
