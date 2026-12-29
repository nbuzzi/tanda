# 056: Signed tokens, and tokens that get new ones

**Status: accepted.** Builds on [055](055-protecting-a-web-app.md). Signing people in with another service (OpenID Connect) is in [058](058-sign-in-with-another-service.md), on top of this.

**Question.** An app on a phone, or another program, has no cookies, so a session does not help it. The owner asked for JWT and the standards around it. JWT has a long list of ways to use it wrongly, and most of the known holes were not in the mathematics. How does Tanda have it without that list?

## What went wrong elsewhere, and what stops it here

[RFC 8725](https://www.rfc-editor.org/rfc/rfc8725) and [RFC 9700](https://www.rfc-editor.org/rfc/rfc9700) have the attacks. Each line has a test.

| Attack | What stops it |
|---|---|
| The token says `"alg": "none"`, or picks another algorithm | The function that the program calls says it: `jwt_check` knows HS256 only, `jwt_from` only what goes with the kind of the public key and with its `alg` |
| The public key, which everybody has, used as the shared key of HS256 | `jwt_from` never makes HMAC. A shared key in a public list is left out |
| A short shared key, found by trying | Less than 32 characters is an error of the program, also in the list of `jwt_check` |
| A token for another program, or from another issuer, that is signed well | `iss` and `aud` are arguments that cannot be left out or be empty |
| A token without an end | It does not count. `jwt_sign` always writes one, of at most 30 days |
| `kid` as a path or an address, `jku`, `x5u`, `jwk` in the head | `kid` is only compared. The others are not read. The address of the keys comes from the program |
| `crit`: something that has to be understood | Nothing is, so such a token does not count |
| A stolen token that gets new ones | Each works once. One that comes back later than 10 seconds ends all tokens of its sign-in |
| Somebody on the way changes the public keys | Only `https`, apart from this computer |
| Many tokens with keys that do not exist, so that the server asks the issuer for each | The issuer is asked at most once a minute |

## Decisions

1. **Six builtins:** `jwt_sign`, `jwt_check`, `jwt_from`, `refresh_start`, `refresh_next`, `refresh_end`, and `http_bearer` to read the header. The signature is checked by [jsonwebtoken](https://github.com/Keats/jsonwebtoken) with AWS-LC, which was there already. The claims are looked at in `crates/secure`, where a test can set the clock.
2. **A token that does not count is a value, `Err(why)`.** It comes from a visitor and is nothing special. A weak key, an empty issuer, and keys that cannot be had for the first time are errors of the program: they are about the server, and a visitor reads `internal error`.
3. **Several keys, the new one first.** `jwt_sign` writes a short hash of its key as `kid`, so a token finds its key. That is all that is needed to change a key without signing everybody out.
4. **`jwt_from` keeps the public keys** for 10 minutes. A token with a new `kid` makes it ask again. When the issuer does not answer, its last keys count for a day, so that its bad day is not ours. While it asks, nobody else is answered, so it waits 5 seconds at most.
5. **30 seconds** is how much two clocks may differ.
6. **Refresh tokens are random numbers, and no JWT.** They have to be taken back, so the server has to know them anyway. Only their SHA-256 is kept, 100000 sign-ins at most, for 30 days at most.
7. **A second use within 10 seconds ends nothing** and gives nothing. Two windows of an app that ask at the same moment are common, and signing people out for it would teach programs to turn the check off.

## Not decided

- **Refresh tokens that outlive the program.** As the sessions of 055, they wait for the library for databases.
- **Signing with a private key**, so that others can check tokens of Tanda without being able to make them. It needs a way to keep the key, and an address that gives out the public half.
- **DPoP and mTLS**, which tie a token to who got it. Few issuers have them.

## What was tried and what not

Tried: tokens with RS256, PS256, ES256, ES384 and EdDSA made with other code in the tests, 20000 tokens with random damage, an issuer that changes its keys, goes away and comes back, and the whole API of `examples/web_tokens.tanda` with the real command. Not tried: the keys of a real issuer such as Google or Microsoft.
