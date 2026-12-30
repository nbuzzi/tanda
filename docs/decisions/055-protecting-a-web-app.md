# 055: What a web app in Tanda is protected from, and what it is not

**Status: accepted for the base (this page). Tokens are in [056](056-tokens.md) and permissions in [057](057-permissions.md). Signing in with others is in [058](058-sign-in-with-another-service.md).** Builds on [010](010-libraries-and-the-system.md), [023](023-imports-annotations-and-services.md), [025](025-wasm-and-ssr-framework.md) and [027](027-handlers-with-types.md).

**Question.** The owner asked on 2026-12-28 that nobody can take apart what is made with Tanda: tokens, OAuth, the standards, data and sessions. `web_serve` read requests strictly and escaped HTML. It had no passwords, no sessions, no random values, and it answered every site. What does a program get without asking, what does it get by asking, and what stays its own work?

**Nothing here is unbreakable, and nobody from outside has reviewed it.** A review is proposed as a condition for 1.0, see the end.

## Who attacks

| Who | What they can do |
|---|---|
| Any visitor | Send any bytes, at any speed, on many connections. Send any text as a name, a field, a path or a header |
| A page of another site, in the browser of a visitor who is signed in | Send requests that carry the cookies of the visitor. Open a WebSocket. It cannot read answers without leave |
| A visitor who is signed in | Ask for the data of somebody else, or do what only others may do |
| Somebody who got a copy of the data | Read every row, and try passwords against their hashes for as long as they like |

Not covered: whoever has the computer of the server or its account, whoever listens on the wire when there is no TLS, and hostile code *inside* the program. For the last one the limits of `needs` help, and [SECURITY.md](../../SECURITY.md) says how far.

## Where it stood, and what this step does

[OWASP Top 10:2025](https://owasp.org/Top10/2025/) and [OWASP API Security Top 10 2023](https://owasp.org/www-project-api-security/). "Program" means that Tanda cannot do it for the program.

| Risk | In 0.3.0 | Now in main | Still open |
|---|---|---|---|
| A01 Broken access control, API1, API3, API5 | `@guard` on a handler | The same, with `session(req)` to know who asks | Whether this visitor may see *this* order: program. Permissions: [057](057-permissions.md) |
| A01, requests from another site (CSRF) | Refused for `@action` only | Refused for everything that is not GET, HEAD or OPTIONS, and for WebSockets | A GET that changes something: program |
| A02 Misconfiguration, API8 | Each preflight was answered with `Access-Control-Allow-Origin: *`, no headers | Closed until `web_allow_origin` names a site. `nosniff`, a referrer policy and a content policy on every answer | TLS and HSTS: the proxy in front |
| A03 Supply chain | One binary, no packages from the network | The same. One new library, `argon2`; the rest uses AWS-LC, which TLS had brought in already | Signed releases, `cargo audit` in the checks |
| A04 Cryptographic failures | SHA-256 only, and nothing that said not to use it for passwords | Argon2id, HMAC, random values, comparison in constant time | Encrypting data at rest |
| A05 Injection: HTML | Text and values of attributes were escaped. The *name* of an attribute could bring a second one with it | Such a name is an error, and a page runs only the scripts that its program wrote | `http_html` takes any text: program |
| A05 Injection: headers, commands, SQL | Line ends in headers refused. `exec` has no shell | The same | SQL: the library for databases has to take values apart from the text |
| A06 Insecure design, API6 | | `rate_limit` | Program |
| A07 Authentication failures, API2 | Everything by hand | Passwords, sessions, cookies, limits on tries | Tokens: [056](056-tokens.md). OpenID Connect: [058](058-sign-in-with-another-service.md). A second factor and passkeys: [059](059-passkeys.md), a proposal |
| A08 Integrity failures | JSON is read as data and into types | The same, and `hmac_sha256` for webhooks | |
| A09 Logging | `500` and the message on a line | A line cannot be forged by what a visitor sent | Who did what and when: program, and the hooks of the backend |
| A10 Exceptional conditions | An error took back the files of its request, and told the visitor its message | The visitor reads `internal error`, and the message stays in the output | |
| API4 Resource consumption | 1 MB for a body, 32 KB for headers | The same, and `rate_limit` | One handler runs at a time, so a slow one keeps the others waiting until its time is over: [060](060-handlers-side-by-side.md) |
| API7 Requests to inside (SSRF), API10 | `needs net` and `--allow-net` name the hosts | The same | A host that is allowed is allowed with every path |
| API9 Inventory | | | A list of all routes: OpenAPI, planned by the backend |

## Decisions

1. **No algorithm is written here.** Random numbers, SHA-256, HMAC and comparison come from [AWS-LC](https://github.com/aws/aws-lc-rs), which `rustls` already used in `tanda` for HTTPS. Argon2 comes from [RustCrypto](https://github.com/RustCrypto/password-hashes). `crates/secure` only decides sizes, strength and what is kept, and has `forbid(unsafe_code)`.
2. **They are builtins of the host.** A value that nobody can guess has to come from the system. So the WebAssembly builds do not carry them, and say so with an error.
3. **`password_hash` has no options.** Argon2id with 19 MiB, 2 rounds and 1 lane is the first choice of the [OWASP cheat sheet](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html). The numbers stand in the text that it gives, so they can grow later and old hashes still fit. `password_check(password, "")` does the same work and says no: a login that looks up the name first would tell by its time which names exist.
4. **A session is a random number in a cookie, and the rest stays on the server.** Only the SHA-256 of the number is kept. Signing in always makes a new one and ends the one before, so a prepared one is worth nothing. It ends after the seconds without use that the program says, and after 30 days in any case.
5. **There is one kind of cookie:** `Path=/; Secure; HttpOnly; SameSite=Lax`, and `__Host-` in the name of the session. Who needs another one writes `Set-Cookie` by hand. Headers of an answer are a map, which has each name once, so a cookie has the key `Set-Cookie#name` there.
6. **No token in forms against forged requests.** Browsers say where a request comes from, in `Sec-Fetch-Site`, and older ones in `Origin`, and a page cannot write either. What says neither is no browser, and has no cookies of a visitor. Only `same-origin` and `none` pass: a subdomain can belong to somebody else.
7. **`web_allow_origin` is the one place that opens the server to another site:** for reading answers, for the question before (`OPTIONS`), for sending, and for WebSockets. `"*"` opens it to all, without cookies.
8. **A page runs the scripts that its program wrote, and no others.** In a node everything from outside is escaped, so each `<script>` in it is one of the program. `http_page` and `@page` name them in `Content-Security-Policy` by hash or by host. `http_html` takes a text that may have anything in it, so its policy leaves scripts alone.
9. **What the program says itself wins.** A header that it sets is not touched.

## What this breaks

- A `@post`, `@put`, `@patch` or `@delete` that pages of another site call answers 403 until `web_allow_origin` names the site. So does a WebSocket.
- An attribute such as `onclick="..."` no longer runs in a page of `http_page` or `@page`. Write `on:click`, or a script.
- The answer 500 has no message. It is in the output of the server.

## What was tried and what not

Tried on Linux: every rule above has a test in `crates/cli/tests/binary/security.rs`, against the real command, or in the crate that has the rule. HMAC has the vectors of RFC 4231, and Argon2 reads a hash of the reference implementation.

Not tried: a real browser from another site, Safari, which may not take `Secure` cookies from `http://localhost`, and a proxy that changes `Host`. Nobody measured the time of `password_check` for a name that is there and one that is not, beyond that both do the same work.

## Not decided

- **Sessions that outlive the program, or belong to several servers.** They need the library for databases. `random_token()` and `sha256` are enough to write them by hand.
- **The address of the visitor.** `HttpRequest` does not have it, so `rate_limit` can count names and keys and not computers. Behind a proxy it has to come from a header that only the proxy may set.
- **`Host` is not checked.** A name of a stranger that points to this computer reaches a server on `127.0.0.1` from a browser (DNS rebinding).
- **A review from outside before 1.0:** of `crates/secure`, `crates/web`, `vm/src/shield.rs` and the limits of `crates/host`.
