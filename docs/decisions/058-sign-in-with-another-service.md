# 058: Sign in with another service

**Status: accepted.** Builds on [055](055-protecting-a-web-app.md) and [056](056-tokens.md).

**Question.** The owner asked for OAuth. What most apps want from it is a button "Sign in with Google". That is [OpenID Connect](https://openid.net/specs/openid-connect-core-1_0.html) on top of OAuth. It has three parties, two trips of the browser and a dozen checks, and leaving out a check does not show: signing in works all the same. How does a program get it with nothing to leave out?

**Decision.** Two builtins, and nothing between them that a program could forget:

```tanda
@get("/signin")
fn signin() -> HttpResponse { oidc_start(issuer, client_id, "https://my.site/back", "email") }

@get("/back")
fn back(req: HttpRequest) -> HttpResponse {
  match oidc_finish(req, client_secret) { Ok(who) => ..., Err(why) => ... }
}
```

The program is a client, as [OAuth 2.1](https://datatracker.ietf.org/doc/draft-ietf-oauth-v2-1/) and [RFC 9700](https://www.rfc-editor.org/rfc/rfc9700) describe one: only the code, always with PKCE (S256), never the implicit way.

| Attack | What stops it |
|---|---|
| A link that signs a visitor in as the attacker | `state` has to fit the cookie of this browser |
| A stolen code, used in another browser | PKCE: its secret is in the cookie of the first browser |
| A token from another try, or for another app | `nonce`, `aud` and `azp` |
| One service that answers in place of another | The issuer is in the signed cookie, its document has to name the same issuer, and `iss` in the address is compared (RFC 9207). It has to be there when the service says that it always sends it |
| A token that nobody signed, or that is over | As in 056 |
| The secret of the app sent somewhere else | The request for the token follows no redirection, and every address has to be `https` |
| A text of the attacker on our page, as `error_description` | Only words of the standard are passed on |

1. **What has to come back is in a cookie** that the program signs with a key of its own, for 10 minutes: `__Host-signin`, which no script reads. So nothing is kept for those who never come back. After a restart, who was on the way has to begin again.
2. **The result is only who it is.** The tokens of the service for its other data are not given to the program. Few need them, and they are one more thing to lose.
3. **The program makes its own session** from `sub`, with `session_start`. The guide says to keep `sub` and the issuer, and not the mail address, which can go to somebody else.
4. **`Err` is what a visitor can cause.** A wrong secret, or a service that does not answer, is an error of the server: the visitor reads `internal error`, and the output says what it was.
5. **`needs net` names every host.** Google uses three. The message says which one is missing.

## Not decided

- Tokens of the service for its other data, such as a calendar, and getting new ones.
- Signing out at the service too, and hearing from it that somebody signed out there.
- Being such a service. A program that wants to sign others in should take one that was reviewed.
- Microsoft with accounts of any company: its document names no single issuer. One company works.
- While `oidc_finish` asks the service, nobody else is answered: 5 seconds at most for each of three requests, and most of the time one.

## What was tried and what not

Tried: the whole way with `examples/web_signin.tanda` against [oidc-provider](https://github.com/panva/node-oidc-provider) 9.16, which is certified, on this computer, with both ways to send the secret. More than 20 wrong answers of a visitor or a service, in the tests. The documents and keys of Google, as far as one gets without an account. Not tried: signing in at Google, Microsoft or another real service, and a real browser.
