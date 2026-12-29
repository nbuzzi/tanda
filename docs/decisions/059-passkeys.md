# 059: Passkeys and a second factor

**Status: proposed. Nothing of this is made.** It would build on [055](055-protecting-a-web-app.md).

**Question.** A password can be told to a wrong site, and a passkey cannot: the browser only uses it for the site that it was made for. Should Tanda have passkeys, and codes from an app on the phone?

**Proposal.** Passkeys ([WebAuthn, level 3](https://www.w3.org/TR/webauthn-3/)), in the same form as [058](058-sign-in-with-another-service.md): two builtins to make a key and two to sign in with it, and the challenge in a signed cookie.

- `passkey_new(user)` and `passkey_kept(req)`: the second one gives what to keep for the user, a text with the public key.
- `passkey_ask()` and `passkey_check(req, kept)`: the second one says who it was.
- The browser needs a script of about 40 lines. `http_page` would bring it, as it brings the one for `on:click`.
- No statement about who made the device (attestation). It is for companies that hand out keys, and it makes everything three times as large.
- Codes from an app (TOTP, RFC 6238) can be stolen by a wrong site as a password can. They are worth it only as a second step for those without a passkey: `totp_new()` and `totp_check(secret, code, last)`, where a code counts once.

**Why it waits.**

1. The format has CBOR, COSE and flags that are easy to read wrongly. It should come from a library that others use and review. [webauthn-rs](https://github.com/kanidm/webauthn-rs) is the known one. Version 0.6.3 brings its own cryptography, beside AWS-LC, and a second reader for CBOR. That has to be weighed first.
2. It can only be tried with a browser. The tests of the site have none yet.
3. What is kept for a user belongs in a database. The one of Tanda is new.

**To decide by the owner:** whether this comes before 1.0, and whether codes from an app come at all.
