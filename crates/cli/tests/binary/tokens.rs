//! Signed tokens, tokens that get new ones, and guards with permissions, tried with the real command.
use super::ecosystem::{header_val, repo_root};
use super::project;
use super::security::Server;

const KEY: &str = "a key for this test, long enough";

/// The value of a field of a flat JSON object
fn field(body: &str, name: &str) -> String {
    let json: serde_json::Value = serde_json::from_str(body).expect(body);
    json[name].as_str().expect(body).to_string()
}

fn bearer(token: &str) -> String {
    format!("Authorization: Bearer {token}\r\n")
}

#[test]
fn an_api_with_tokens_and_roles() {
    let dir = project();
    let example = repo_root().join("examples/web_tokens.tanda");
    let server = Server::with(dir.path(), &["--allow-env=TOKEN_KEY", example.to_str().unwrap()], &[("TOKEN_KEY", KEY)]);
    let sign_in = |name: &str, password: &str| server.json("/tokens", &format!("{{\"name\":\"{name}\",\"password\":\"{password}\"}}"));

    let wrong = sign_in("ana", "guess");
    assert_eq!((wrong.0, &wrong.2), (401, &sign_in("nobody", "guess").2));
    let (status, _, body) = sign_in("ana", "open sesame");
    assert_eq!(status, 200, "{body}");
    let (access, refresh) = (field(&body, "access"), field(&body, "refresh"));

    assert_eq!(server.ask("GET", "/orders", &bearer(&access)).0, 200);
    let (status, headers, _) = server.ask("GET", "/orders", "");
    assert_eq!((status, header_val(&headers, "www-authenticate")), (401, Some("Bearer")));
    assert_eq!(server.ask("GET", "/orders", &format!("Authorization: Basic {access}\r\n")).0, 401);
    // A token with another ending, without its signature, and with another algorithm in its head
    let parts: Vec<&str> = access.split('.').collect();
    let none = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0";
    for bad in [
        format!("{}.{}.{}", parts[0], parts[1], "A".repeat(43)),
        format!("{}.{}.", parts[0], parts[1]),
        format!("{none}.{}.", parts[1]),
        format!("{none}.{}.{}", parts[1], parts[2]),
    ] {
        assert_eq!(server.ask("GET", "/orders", &bearer(&bad)).0, 401, "{bad}");
    }

    // Ana sells, and Leo only reads.
    let leo = field(&sign_in("leo", "open sesame").2, "access");
    assert_eq!(server.ask("GET", "/orders", &bearer(&leo)).0, 200);
    let (status, _, body) = server.ask("DELETE", "/orders/7", &bearer(&leo));
    assert_eq!((status, body.trim()), (403, "{\"error\":\"this needs orders:write\"}"));
    assert_eq!(server.ask("DELETE", "/orders/7", &bearer(&access)).2, "\"order 7 is gone\"");

    // Each refresh token works once, and signing out ends the last one.
    let again = |token: &str| server.json("/tokens/refresh", &format!("{{\"refresh\":\"{token}\"}}"));
    let (status, _, body) = again(&refresh);
    assert_eq!(status, 200, "{body}");
    let next = field(&body, "refresh");
    assert_eq!(server.ask("GET", "/orders", &bearer(&field(&body, "access"))).0, 200);
    assert_eq!(again(&refresh).0, 401);
    assert_eq!(server.json("/tokens/end", &format!("{{\"refresh\":\"{next}\"}}")).0, 200);
    assert_eq!(again(&next).0, 401);

    // Whoever has another key makes tokens that count for nothing here.
    let other = Server::with(dir.path(), &["--allow-env=TOKEN_KEY", example.to_str().unwrap()], &[("TOKEN_KEY", &KEY.to_uppercase())]);
    assert_eq!(other.ask("GET", "/orders", &bearer(&access)).0, 401);
}

#[test]
fn a_program_with_a_weak_key_does_not_start() {
    let dir = project();
    let example = repo_root().join("examples/web_tokens.tanda");
    let mut command = super::command(dir.path(), &["--allow-listen=127.0.0.1:0", "--allow-env=TOKEN_KEY", example.to_str().unwrap()]);
    let out = command.env("TOKEN_KEY", "secret").output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("32 random characters"), "{out:?}");
}
