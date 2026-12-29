//! Signing in with another service, tried with the real command against a service in the test, which also plays wrong ones.
use super::ecosystem::{header_val, repo_root};
use super::project;
use super::security::Server;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use base64::prelude::{Engine, BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const SECRET: &str = "a+b:c%&d";

fn b64(bytes: &[u8]) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(bytes)
}

/// What the service does next. Each test changes what it needs.
struct Play {
    /// Claims that stand in place of the right ones. Null takes one away.
    claims: Value,
    header: Value,
    key: Arc<EcdsaKeyPair>,
    /// In place of the answer with the token: a status, headers and a body
    answer: Option<(u16, String, String)>,
    about: Value,
    nonce: String,
    /// Requests for a token: their headers and the form
    asked: Vec<(String, HashMap<String, String>)>,
}

struct Service {
    issuer: String,
    play: Arc<Mutex<Play>>,
}

fn pair() -> Arc<EcdsaKeyPair> {
    Arc::new(EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).unwrap())
}

fn form(text: &str) -> HashMap<String, String> {
    tanda_web::form::parse_form(text.as_bytes()).unwrap().into_iter().collect()
}

impl Service {
    fn start() -> Service {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let issuer = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let key = pair();
        let point = key.public_key().as_ref().to_vec();
        let keys =
            json!({"keys": [{"kty": "EC", "crv": "P-256", "kid": "k", "x": b64(&point[1..33]), "y": b64(&point[33..])}]}).to_string();
        let about = json!({
            "issuer": issuer, "authorization_endpoint": format!("{issuer}/go?tenant=7"), "token_endpoint": format!("{issuer}/token"),
            "jwks_uri": format!("{issuer}/keys"),
        });
        let play = Play { claims: json!({}), header: json!({}), key, answer: None, about, nonce: String::new(), asked: vec![] };
        let play = Arc::new(Mutex::new(play));
        let (shared, own) = (play.clone(), issuer.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let (mut seen, mut one) = (vec![], [0]);
                while !seen.ends_with(b"\r\n\r\n") && stream.read(&mut one).is_ok_and(|n| n == 1) {
                    seen.push(one[0]);
                }
                let head = String::from_utf8(seen).unwrap();
                let long = head.to_lowercase().split("content-length: ").nth(1).map_or(0, |t| t.lines().next().unwrap().parse().unwrap());
                let mut body = vec![0; long];
                stream.read_exact(&mut body).unwrap();
                let mut play = shared.lock().unwrap();
                let (status, more, text) = match head.split(' ').nth(1).unwrap() {
                    "/.well-known/openid-configuration" => (200, String::new(), play.about.to_string()),
                    "/keys" => (200, String::new(), keys.clone()),
                    "/token" => {
                        play.asked.push((head.clone(), form(std::str::from_utf8(&body).unwrap())));
                        play.answer.clone().unwrap_or_else(|| (200, String::new(), json!({"id_token": play.token(&own)}).to_string()))
                    }
                    other => panic!("nobody should ask for {other}"),
                };
                let long = text.len();
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {long}\r\nConnection: close\r\n{more}\r\n{text}");
            }
        });
        Service { issuer, play }
    }

    fn change(&self, change: impl FnOnce(&mut Play)) {
        change(&mut self.play.lock().unwrap());
    }

    fn app(&self, dir: &std::path::Path) -> Server {
        let example = repo_root().join("examples/web_signin.tanda");
        let env = [("ISSUER", &*self.issuer), ("CLIENT_ID", "the shop"), ("CLIENT_SECRET", SECRET), ("BACK", "http://localhost/back")];
        Server::with(dir, &["--allow-net=127.0.0.1", "--allow-env", example.to_str().unwrap()], &env)
    }
}

impl Play {
    fn token(&self, issuer: &str) -> String {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let mut claims =
            json!({"iss": issuer, "aud": "the shop", "sub": "7", "name": "Ana", "iat": now, "exp": now + 60, "nonce": self.nonce});
        let mut header = json!({"alg": "ES256", "kid": "k"});
        for (to, from) in [(&mut claims, &self.claims), (&mut header, &self.header)] {
            to.as_object_mut().unwrap().extend(from.as_object().unwrap().clone());
        }
        let signed = format!("{}.{}", b64(header.to_string().as_bytes()), b64(claims.to_string().as_bytes()));
        format!("{signed}.{}", b64(self.key.sign(&SystemRandom::new(), signed.as_bytes()).unwrap().as_ref()))
    }
}

/// A visitor whom the app sent to the service: the cookie, and what stands in the address
fn begin(service: &Service, app: &Server) -> (String, HashMap<String, String>) {
    let (status, headers, _) = app.ask("GET", "/signin", "");
    assert_eq!(status, 303);
    let to = header_val(&headers, "location").unwrap();
    let query = form(to.strip_prefix(&format!("{}/go?", service.issuer)).expect(to));
    service.change(|play| play.nonce = query["nonce"].clone());
    let set = header_val(&headers, "set-cookie").unwrap();
    assert!(set.starts_with("__Host-signin=") && set.ends_with("; Path=/; Max-Age=600; Secure; HttpOnly; SameSite=Lax"), "{set}");
    (format!("Cookie: {}\r\n", set.split(';').next().unwrap()), query)
}

/// They come back with a code: the status, and what the app says
fn back(app: &Server, cookie: &str, state: &str, more: &str) -> (u16, String) {
    let (status, _, body) = app.ask("GET", &format!("/back?code=the+code&state={state}{more}"), cookie);
    (status, body)
}

#[test]
fn a_visitor_signs_in_with_another_service() {
    let (dir, service) = (project(), Service::start());
    let app = service.app(dir.path());
    let (cookie, query) = begin(&service, &app);
    // What stood in the address of the service stays.
    assert_eq!((&*query["tenant"], &*query["response_type"], &*query["client_id"]), ("7", "code", "the shop"));
    assert_eq!((&*query["scope"], &*query["redirect_uri"]), ("openid email profile", "http://localhost/back"));
    assert_eq!((&*query["code_challenge_method"], query["state"].len(), query["nonce"].len()), ("S256", 43, 43));

    let (status, headers, body) = app.ask("GET", &format!("/back?code=the+code&state={}", query["state"]), &cookie);
    assert_eq!((status, header_val(&headers, "location")), (303, Some("/")), "{body}");
    let session = format!("Cookie: {}\r\n", header_val(&headers, "set-cookie").unwrap().split(';').next().unwrap());
    assert!(app.ask("GET", "/", &session).2.contains("Hello Ana"));

    let play = service.play.lock().unwrap();
    let [(head, sent)] = &play.asked[..] else { panic!("{:?}", play.asked) };
    let login =
        head.lines().find_map(|l| l.to_lowercase().starts_with("authorization: basic ").then(|| &l["authorization: basic ".len()..]));
    // RFC 6749, 2.3.1: both are written as in a form first.
    assert_eq!(BASE64_STANDARD.decode(login.unwrap()).unwrap(), b"the+shop:a%2Bb%3Ac%25%26d");
    assert_eq!((&*sent["grant_type"], &*sent["code"], &*sent["redirect_uri"]), ("authorization_code", "the code", "http://localhost/back"));
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, sent["code_verifier"].as_bytes());
    assert_eq!(b64(digest.as_ref()), query["code_challenge"]);
    assert!(!sent.contains_key("client_secret"));
}

#[test]
fn an_answer_for_somebody_else_signs_nobody_in() {
    let (dir, service) = (project(), Service::start());
    let app = service.app(dir.path());
    let (mine, query) = begin(&service, &app);
    let (other, theirs) = begin(&service, &app);
    let state = &query["state"];
    let says = |cookie: &str, state: &str, more: &str| {
        let (status, body) = back(&app, cookie, state, more);
        assert_eq!(status, 401, "{body}");
        body.strip_prefix("not signed in: ").expect(&body).to_string()
    };
    assert_eq!(says("", state, ""), "nobody began to sign in here, or it took too long");
    assert_eq!(says("Cookie: __Host-signin=a.b.c\r\n", state, ""), "nobody began to sign in here, or it took too long");
    // A link with the code of the attacker, opened by a visitor who was about to sign in
    assert_eq!(says(&other, state, ""), "this answer belongs to another try to sign in");
    assert_eq!(says(&mine, &theirs["state"], ""), "this answer belongs to another try to sign in");
    assert_eq!(says(&mine, "", ""), "this answer belongs to another try to sign in");
    assert_eq!(says(&mine, state, "&iss=https%3A%2F%2Fevil.example"), "this answer comes from another service");
    assert_eq!(says(&mine, state, "&error=access_denied"), "access_denied: the visitor or the service said no");
    assert_eq!(says(&mine, state, "&error=%3Cb%3Ecall+555"), "the service refused");
    assert!(service.play.lock().unwrap().asked.is_empty(), "no code was sent to the service");
}

#[test]
fn a_wrong_token_signs_nobody_in() {
    let (dir, service) = (project(), Service::start());
    let app = service.app(dir.path());
    let right = service.play.lock().unwrap().key.clone();
    let tried = |claims: Value, header: Value, key: &Arc<EcdsaKeyPair>, want: &str| {
        let (cookie, query) = begin(&service, &app);
        service.change(|play| (play.claims, play.header, play.key) = (claims, header, key.clone()));
        assert_eq!(back(&app, &cookie, &query["state"], ""), (401, format!("not signed in: {want}")));
    };
    let none = json!({});
    tried(json!({"nonce": "old"}), none.clone(), &right, "the token belongs to another try to sign in");
    tried(json!({"nonce": null}), none.clone(), &right, "the token belongs to another try to sign in");
    tried(json!({"aud": "bank"}), none.clone(), &right, "the token is for somebody else");
    tried(json!({"aud": ["the shop", "bank"]}), none.clone(), &right, "the token was made for another app");
    tried(json!({"azp": "bank"}), none.clone(), &right, "the token was made for another app");
    tried(json!({"iss": "https://evil.example"}), none.clone(), &right, "the token is from another issuer");
    tried(json!({"exp": 1000}), none.clone(), &right, "the token is over");
    tried(json!({"sub": null}), none.clone(), &right, "the token does not say who it is about");
    tried(none.clone(), none.clone(), &pair(), "the signature is wrong");
    tried(none.clone(), json!({"alg": "none"}), &right, "this is not a signed token");
    tried(none.clone(), json!({"alg": "HS256"}), &right, "the token is signed in a way that does not go with the key of the issuer");
    // And after all of that the right one still counts.
    service.change(|play| (play.claims, play.header) = (json!({}), json!({})));
    let (cookie, query) = begin(&service, &app);
    service.change(|play| play.key = right.clone());
    assert_eq!(back(&app, &cookie, &query["state"], "").0, 303);
}

#[test]
fn a_service_that_refuses_or_lies() {
    let (dir, service) = (project(), Service::start());
    let app = service.app(dir.path());
    let answers = |status: u16, headers: &str, body: &str| {
        let (cookie, query) = begin(&service, &app);
        service.change(|play| play.answer = Some((status, headers.into(), body.into())));
        back(&app, &cookie, &query["state"], "")
    };
    // The visitor came with a bad code.
    assert_eq!(
        answers(400, "", "{\"error\":\"invalid_grant\"}"),
        (401, "not signed in: the code does not count, or was used before".into())
    );
    // This is for who runs the server, and the visitor does not see it. The secret stands nowhere.
    let internal = (500, "{\"error\":\"internal error\"}".to_string());
    assert_eq!(answers(401, "", "{\"error\":\"invalid_client\"}"), internal);
    assert!(app.printed("invalid_client").contains("/token answered 401"));
    // The secret goes to this address and to no other.
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    let to = format!("Location: http://{}/token\r\n", elsewhere.local_addr().unwrap());
    elsewhere.set_nonblocking(true).unwrap();
    assert_eq!(answers(307, &to, ""), internal);
    assert!(app.printed("leads elsewhere").contains("status 307"));
    assert!(elsewhere.accept().is_err());
    assert_eq!(answers(200, "", "{}"), internal);
    let printed = app.printed("gave no id_token");
    assert!(!printed.contains(SECRET) && !printed.contains("a%2Bb"), "{printed}");

    // A service that speaks for another one, one without protection, and one that always says its name when the visitor comes back
    for (field, value) in [("issuer", "https://accounts.example"), ("token_endpoint", "http://evil.example/token")] {
        let service = Service::start();
        service.change(|play| play.about[field] = value.into());
        let app = service.app(dir.path());
        assert_eq!(app.ask("GET", "/signin", "").0, 500, "{field}");
        app.printed(value);
    }
    let service = Service::start();
    service.change(|play| play.about["authorization_response_iss_parameter_supported"] = true.into());
    let app = service.app(dir.path());
    let (cookie, query) = begin(&service, &app);
    assert_eq!(
        back(&app, &cookie, &query["state"], ""),
        (401, "not signed in: this answer does not say which service it comes from".into())
    );
    let named = format!("&iss={}", service.issuer.replace(':', "%3A").replace('/', "%2F"));
    assert_eq!(back(&app, &cookie, &query["state"], &named).0, 303);

    // The other way to send the secret
    let service = Service::start();
    service.change(|play| play.about["token_endpoint_auth_methods_supported"] = json!(["client_secret_post"]));
    let app = service.app(dir.path());
    let (cookie, query) = begin(&service, &app);
    assert_eq!(back(&app, &cookie, &query["state"], "").0, 303);
    let play = service.play.lock().unwrap();
    assert_eq!((&*play.asked[0].1["client_id"], &*play.asked[0].1["client_secret"]), ("the shop", SECRET));
    assert!(!play.asked[0].0.to_lowercase().contains("authorization:"));
}
