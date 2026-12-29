//! Signing in with another service (OpenID Connect Core 1.0, with the code and PKCE, as OAuth 2.1 asks for).
//!
//! What has to come back with the visitor travels in a cookie that this program signed: the state, the nonce, the secret of PKCE, and which
//! service it was. So nothing is kept for those who never come back, and an answer that was meant for another browser fits nowhere.
use crate::secure::{cookie, now, trouble};
use crate::tokens::{answer, bad, protected, FRESH, WAIT};
use crate::{net, record, text, wrong, LocalHost};
use std::sync::Arc;
use tanda_core::value::{Key, Map};
use tanda_core::{Error, Value};
use tanda_secure::token::{self, Expect};
use tanda_secure::{challenge, same};
use tanda_web::cookie::{guarded, SET_COOKIE, SIGN_IN};
use url::Url;

type Json = serde_json::Value;

/// So many seconds a visitor has to sign in at the other service.
const ON_THE_WAY: u64 = 600;
/// Who makes the token in the cookie, and for whom. No other token of the program can stand in for it, because its key is another one.
const OWN: (&str, &str) = ("tanda", "sign-in");

/// What a service says about itself
struct Service {
    authorize: String,
    token: String,
    keys: String,
    /// It takes the secret only in the body of the request.
    in_body: bool,
    /// It always says who it is when the visitor comes back (RFC 9207).
    names_itself: bool,
}

impl Service {
    fn read(about: &str, issuer: &str) -> Result<Service, String> {
        let about: Json = serde_json::from_str(about).map_err(|_| "is not JSON".to_string())?;
        // Discovery 1.0, 4.3: otherwise one service could speak for another.
        if about["issuer"].as_str() != Some(issuer) {
            return Err(format!("says that it is {}, and not {issuer}", about["issuer"]));
        }
        let place = |name: &str| {
            let place = about[name].as_str().ok_or_else(|| format!("has no {name}"))?;
            protected(place).map(|()| place.to_string()).map_err(|e| format!("has a {name} that cannot be used: {}", e.msg))
        };
        let ways = about["token_endpoint_auth_methods_supported"].as_array();
        let knows = |way: &str| ways.is_some_and(|ways| ways.iter().any(|w| w == way));
        Ok(Service {
            authorize: place("authorization_endpoint")?,
            token: place("token_endpoint")?,
            keys: place("jwks_uri")?,
            in_body: !knows("client_secret_basic") && knows("client_secret_post"),
            names_itself: about["authorization_response_iss_parameter_supported"] == true,
        })
    }
}

/// As a form writes it, which RFC 6749, 2.3.1 wants also in the header
fn encoded(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

/// A field of the query of an `HttpRequest`
fn asked<'a>(args: &'a [Value], name: &str) -> Result<Option<&'a str>, Error> {
    let Some(Value::Record(request)) = args.first() else { return Err(wrong()) };
    let at = request.names.iter().position(|field| &**field == "query").ok_or_else(wrong)?;
    let Value::Map(query) = &request.fields[at] else { return Err(wrong()) };
    Ok(query.get(&Key(Value::str(name))).and_then(|value| if let Value::Str(text) = value { Some(&**text) } else { None }))
}

impl LocalHost {
    pub fn sign_in(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        match name {
            "oidc_start" => self.oidc_start(text(args, 0)?, text(args, 1)?, text(args, 2)?, text(args, 3)?),
            "oidc_finish" => self.oidc_finish(args),
            _ => Err(wrong()),
        }
    }

    fn service(&self, issuer: &str) -> Result<Service, Error> {
        protected(issuer)?;
        let address = format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'));
        let about = self.keys_of(&address, FRESH)?;
        Service::read(&about, issuer).map_err(|why| Error::new("R013", format!("{address} {why}")))
    }

    fn own_key(&self) -> Result<&str, Error> {
        if let Some(key) = self.visitors.sign_in.get() {
            return Ok(key);
        }
        let new = tanda_secure::token().map_err(trouble)?;
        Ok(self.visitors.sign_in.get_or_init(|| new))
    }

    fn oidc_start(&self, issuer: &str, client: &str, back: &str, scope: &str) -> Result<Value, Error> {
        if client.is_empty() {
            return Err(bad("client_id is empty: the service gives one to each app"));
        }
        protected(back)?;
        let service = self.service(issuer)?;
        let (state, nonce, secret) = (tanda_secure::token(), tanda_secure::token(), tanda_secure::token());
        let (state, nonce, secret) = (state.map_err(trouble)?, nonce.map_err(trouble)?, secret.map_err(trouble)?);
        let mut words: Vec<&str> = scope.split_whitespace().filter(|word| *word != "openid").collect();
        words.insert(0, "openid");
        let mut to = Url::parse(&service.authorize).map_err(|e| bad(format!("{}: {e}", service.authorize)))?;
        to.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", client),
            ("redirect_uri", back),
            ("scope", &words.join(" ")),
            ("state", &state),
            ("nonce", &nonce),
            ("code_challenge", &challenge(&secret)),
            ("code_challenge_method", "S256"),
        ]);
        let Json::Object(kept) = serde_json::json!({
            "iss": OWN.0, "aud": OWN.1, "at": issuer, "client": client, "back": back, "state": state, "nonce": nonce, "secret": secret,
        }) else {
            return Err(wrong());
        };
        let kept = token::sign(kept, self.own_key()?, ON_THE_WAY, now()).map_err(trouble)?;
        let line = guarded(SIGN_IN, &kept, ON_THE_WAY as i64).to_header().map_err(|e| bad(e.to_string()))?;
        let headers = [("Location", to.as_str()), (&format!("{SET_COOKIE}{SIGN_IN}"), &line), ("Cache-Control", "no-store")];
        let headers: Map = headers.into_iter().map(|(name, value)| (Key(Value::str(name)), Value::str(value))).collect();
        Ok(record("HttpResponse", vec![Value::Int(303), Value::str(""), Value::Map(Arc::new(headers))]))
    }

    /// `Err` of Tanda is what a visitor can cause. An error is for who runs the server: a wrong secret, or a service that does not answer.
    fn oidc_finish(&self, args: &[Value]) -> Result<Value, Error> {
        let no = |why: &str| Ok(Value::Err(Arc::new(Value::str(why))));
        let secret = text(args, 1)?;
        let Some(kept) = cookie(args, SIGN_IN)? else { return no("nobody began to sign in here, or it took too long") };
        let own = Expect { issuer: OWN.0, audience: OWN.1, now: now() };
        let Ok(kept) = token::check(&kept, &[self.own_key()?], own) else { return no("nobody began to sign in here, or it took too long") };
        let kept = |name: &str| kept[name].as_str().unwrap_or_default();
        // Whoever sends somebody else here with a code of their own does not know the state of this browser.
        if !asked(args, "state")?.is_some_and(|state| same(state.as_bytes(), kept("state").as_bytes())) {
            return no("this answer belongs to another try to sign in");
        }
        let issuer = kept("at");
        let service = self.service(issuer)?;
        match asked(args, "iss")? {
            Some(named) if named != issuer => return no("this answer comes from another service"),
            None if service.names_itself => return no("this answer does not say which service it comes from"),
            _ => {}
        }
        if let Some(error) = asked(args, "error")? {
            // Only the words of the standard are passed on. Anybody can write this address.
            return no(match error {
                "access_denied" => "access_denied: the visitor or the service said no",
                "login_required" | "interaction_required" | "consent_required" | "account_selection_required" => {
                    "the service wants to ask the visitor"
                }
                _ => "the service refused",
            });
        }
        let Some(code) = asked(args, "code")? else { return no("the answer has no code") };
        let Some(signed) = self.exchange(&service, code, kept("client"), secret, kept("back"), kept("secret"))? else {
            return no("the code does not count, or was used before");
        };
        let expect = Expect { issuer, audience: kept("client"), now: now() };
        let found = self.signed_elsewhere(&signed, &service.keys, expect)?.and_then(|claims| judge(claims, kept("nonce"), kept("client")));
        Ok(answer(found))
    }

    /// The signed token for a code. None when the service does not take the code.
    fn exchange(&self, service: &Service, code: &str, client: &str, secret: &str, back: &str, own: &str) -> Result<Option<String>, Error> {
        let mut form = url::form_urlencoded::Serializer::new(String::new());
        form.extend_pairs([("grant_type", "authorization_code"), ("code", code), ("redirect_uri", back), ("code_verifier", own)]);
        let login = format!("Basic {}", tanda_secure::base64(format!("{}:{}", encoded(client), encoded(secret)).as_bytes()));
        let mut headers = vec![("content-type", "application/x-www-form-urlencoded"), ("accept", "application/json")];
        if secret.is_empty() || service.in_body {
            form.append_pair("client_id", client);
        } else {
            headers.push(("authorization", &login));
        }
        if !secret.is_empty() && service.in_body {
            form.append_pair("client_secret", secret);
        }
        let body = form.finish();
        let ask = net::Ask { method: net::Method::POST, body: Some(&body), headers: &headers, any_status: true, only_here: true };
        let resp = self.http_within(&service.token, ask, WAIT)?;
        let said: Json = serde_json::from_str(&resp.body).unwrap_or_default();
        if resp.status == 200 {
            let signed = said["id_token"].as_str().map(str::to_string);
            return signed.map(Some).ok_or_else(|| Error::new("R013", format!("{} gave no id_token", service.token)));
        }
        if said["error"] == "invalid_grant" {
            return Ok(None);
        }
        // Not all of it: a service may repeat what was sent.
        let error = said["error"].as_str().unwrap_or("no reason").chars().take(60).collect::<String>();
        Err(Error::new("R013", format!("{} answered {}: {error}", service.token, resp.status)))
    }
}

/// Core 1.0, 3.1.3.7: what is left after the signature, the issuer, the audience and the time
fn judge(claims: Json, nonce: &str, client: &str) -> Result<Json, token::No> {
    let no = |why: &str| Err(token::No::Because(why.into()));
    if !claims["nonce"].as_str().is_some_and(|found| same(found.as_bytes(), nonce.as_bytes())) {
        return no("the token belongs to another try to sign in");
    }
    let several = claims["aud"].as_array().is_some_and(|all| all.len() > 1);
    if claims.get("azp").map_or(several, |azp| azp != client) {
        return no("the token was made for another app");
    }
    if !claims["sub"].as_str().is_some_and(|sub| !sub.is_empty()) {
        return no("the token does not say who it is about");
    }
    Ok(claims)
}
