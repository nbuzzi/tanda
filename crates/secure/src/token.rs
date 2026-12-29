//! Signed tokens (JWT, RFC 7519), as strictly as RFC 8725 asks for.
//!
//! What a token says about itself decides nothing: the caller names the algorithm by the function that is called, and the keys, the issuer
//! and the audience by its arguments. A token that is its own judge is how `"alg": "none"`, and a public key used as a shared secret, got
//! through elsewhere. The signature is checked by `jsonwebtoken` with AWS-LC, and the claims here, where the clock is an argument.
use crate::{hash, Trouble};
use jsonwebtoken::jwk::{AlgorithmParameters, EllipticCurve, Jwk, KeyAlgorithm, PublicKeyUse};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde_json::{Map, Value};

/// The least bytes of a shared key: as many as the hash has (RFC 7518, 3.2).
pub const LEAST_KEY: usize = 32;
/// The most bytes of a token. Longer ones do not fit into a header anyway.
const MOST_TOKEN: usize = 16 * 1024;
/// So many seconds two clocks may differ.
const LEEWAY: u64 = 30;
/// So many keys are tried for a token that does not name one.
const MOST_KEYS: usize = 16;

/// Who has to have made the token, and for whom
#[derive(Clone, Copy)]
pub struct Expect<'a> {
    pub issuer: &'a str,
    pub audience: &'a str,
    pub now: u64,
}

/// Why a token does not count
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum No {
    /// None of the keys has the name that the token gives. The issuer may have new ones.
    UnknownKey,
    Because(String),
}

impl std::fmt::Display for No {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            No::UnknownKey => f.write_str("the token was signed with a key that is not known"),
            No::Because(why) => f.write_str(why),
        }
    }
}

fn no(why: impl Into<String>) -> No {
    No::Because(why.into())
}

fn long_enough(key: &str) -> Result<(), Trouble> {
    if key.len() < LEAST_KEY {
        return Err(Trouble(format!("a key for tokens has {LEAST_KEY} characters or more: random_token() gives one")));
    }
    Ok(())
}

/// A name for a shared key that says nothing about it, so that a token finds its key when there are several.
fn name(key: &str) -> String {
    hash(&[b"tanda key ", key.as_bytes()].concat())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// A token with these claims, signed with a shared key (HS256). It counts for so many seconds.
pub fn sign(mut claims: Map<String, Value>, key: &str, seconds: u64, now: u64) -> Result<String, Trouble> {
    long_enough(key)?;
    for claim in ["iss", "aud"] {
        if !claims.get(claim).is_some_and(|value| value.as_str().is_some_and(|text| !text.is_empty())) {
            return Err(Trouble(format!("a token needs {claim} as a text: iss is who makes it, and aud is for whom")));
        }
    }
    for claim in ["exp", "iat"] {
        if claims.contains_key(claim) {
            return Err(Trouble(format!("{claim} comes from the clock and the seconds, and not from the claims")));
        }
    }
    claims.insert("iat".into(), now.into());
    claims.insert("exp".into(), now.saturating_add(seconds).into());
    let header = Header { kid: Some(name(key)), ..Header::new(Algorithm::HS256) };
    let secret = EncodingKey::from_secret(key.as_bytes()).map_err(|_| Trouble("this key cannot be used".into()))?;
    jsonwebtoken::encode(&header, &claims, &secret).map_err(|_| Trouble("the token cannot be made".into()))
}

/// Can these keys be used at all? This is about the program, and not about a token.
pub fn usable(keys: &[&str]) -> Result<(), Trouble> {
    if keys.is_empty() {
        return Err(Trouble("there is no key to check a token with".into()));
    }
    keys.iter().try_for_each(|key| long_enough(key))
}

/// The claims of a token that `sign` made with one of these keys. The first one is for new tokens, and the others are on their way out.
pub fn check(token: &str, keys: &[&str], expect: Expect) -> Result<Value, No> {
    let header = header(token)?;
    if header.alg != Algorithm::HS256 {
        return Err(no("the token is not signed as the ones of this server are"));
    }
    let fits: Vec<&&str> = keys.iter().filter(|key| header.kid.as_ref().is_none_or(|kid| *kid == name(key))).take(MOST_KEYS).collect();
    if fits.is_empty() {
        return Err(No::UnknownKey);
    }
    let mut last = no("there is no key");
    for key in fits {
        long_enough(key).map_err(|e| no(e.0))?;
        let key = DecodingKey::from_secret(key.as_bytes()).map_err(|_| no("this key cannot be used"))?;
        match signed(token, &key, vec![Algorithm::HS256]) {
            Ok(claims) => return judge(claims, expect),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// The claims of a token of somebody else, by the public keys that they give out (RFC 7517).
pub fn check_public(token: &str, keys: &str, expect: Expect) -> Result<Value, No> {
    let header = header(token)?;
    let set: Value = serde_json::from_str(keys).map_err(|_| no("the keys of the issuer are not JSON"))?;
    let list = set.get("keys").and_then(Value::as_array).ok_or_else(|| no("the keys of the issuer have no list `keys`"))?;
    // One key that is not understood does not make the others useless.
    let all =
        list.iter().filter_map(|key| serde_json::from_value::<Jwk>(key.clone()).ok()).filter_map(|key| Some((algorithms(&key)?, key)));
    let mut fits: Vec<(Vec<Algorithm>, Jwk)> = match &header.kid {
        Some(kid) => all.filter(|(_, key)| key.common.key_id.as_ref() == Some(kid)).collect(),
        None => all.collect(),
    };
    fits.truncate(MOST_KEYS);
    if fits.is_empty() {
        return Err(No::UnknownKey);
    }
    let mut last = no("the token is signed in a way that does not go with the key of the issuer");
    for (algorithms, key) in fits {
        if !algorithms.contains(&header.alg) {
            continue;
        }
        let key = DecodingKey::from_jwk(&key).map_err(|_| no("the key of the issuer cannot be read"))?;
        match signed(token, &key, vec![header.alg]) {
            Ok(claims) => return judge(claims, expect),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// What a public key may be used for. Never a shared secret: whoever can read the list could sign with that.
fn algorithms(key: &Jwk) -> Option<Vec<Algorithm>> {
    if !matches!(key.common.public_key_use, None | Some(PublicKeyUse::Signature)) {
        return None;
    }
    let family = match &key.algorithm {
        AlgorithmParameters::RSA(_) => {
            vec![Algorithm::RS256, Algorithm::RS384, Algorithm::RS512, Algorithm::PS256, Algorithm::PS384, Algorithm::PS512]
        }
        AlgorithmParameters::EllipticCurve(curve) => match curve.curve {
            EllipticCurve::P256 => vec![Algorithm::ES256],
            EllipticCurve::P384 => vec![Algorithm::ES384],
            _ => return None,
        },
        AlgorithmParameters::OctetKeyPair(curve) if curve.curve == EllipticCurve::Ed25519 => vec![Algorithm::EdDSA],
        _ => return None,
    };
    let named = match key.common.key_algorithm {
        None => return Some(family),
        Some(KeyAlgorithm::RS256) => Algorithm::RS256,
        Some(KeyAlgorithm::RS384) => Algorithm::RS384,
        Some(KeyAlgorithm::RS512) => Algorithm::RS512,
        Some(KeyAlgorithm::PS256) => Algorithm::PS256,
        Some(KeyAlgorithm::PS384) => Algorithm::PS384,
        Some(KeyAlgorithm::PS512) => Algorithm::PS512,
        Some(KeyAlgorithm::ES256) => Algorithm::ES256,
        Some(KeyAlgorithm::ES384) => Algorithm::ES384,
        Some(KeyAlgorithm::EdDSA) => Algorithm::EdDSA,
        Some(_) => return None,
    };
    family.contains(&named).then(|| vec![named])
}

fn header(token: &str) -> Result<Header, No> {
    if token.len() > MOST_TOKEN {
        return Err(no("the token is too long"));
    }
    // An unknown algorithm, `none` among them, does not get past this line.
    let header = jsonwebtoken::decode_header(token).map_err(|_| no("this is not a signed token"))?;
    // RFC 7515, 4.1.11: what has to be understood and is not. Nothing is, here.
    if header.crit.is_some() {
        return Err(no("the token asks for something that is not known here"));
    }
    Ok(header)
}

/// The claims, when the signature is right. Everything else is looked at by `judge`.
fn signed(token: &str, key: &DecodingKey, algorithms: Vec<Algorithm>) -> Result<Value, No> {
    let mut only = Validation::new(algorithms[0]);
    only.algorithms = algorithms;
    only.required_spec_claims.clear();
    (only.validate_exp, only.validate_nbf, only.validate_aud) = (false, false, false);
    jsonwebtoken::decode::<Value>(token, key, &only).map(|data| data.claims).map_err(|_| no("the signature is wrong"))
}

/// Is it for here, from who it should be, and does it count now? A claim of another kind than the standard says is no claim.
fn judge(claims: Value, expect: Expect) -> Result<Value, No> {
    if expect.issuer.is_empty() || expect.audience.is_empty() {
        return Err(no("the issuer and the audience that are expected are empty"));
    }
    if claims.get("iss").and_then(Value::as_str) != Some(expect.issuer) {
        return Err(no("the token is from another issuer"));
    }
    let for_here = match claims.get("aud") {
        Some(Value::String(one)) => one == expect.audience,
        Some(Value::Array(all)) => all.iter().any(|one| one.as_str() == Some(expect.audience)),
        _ => false,
    };
    if !for_here {
        return Err(no("the token is for somebody else"));
    }
    // RFC 7519, 2: a number of seconds, which may have a fraction.
    let time = |name: &str| match claims.get(name) {
        None => Ok(None),
        Some(value) => {
            let seconds = value.as_f64().filter(|time| time.is_finite() && *time >= 0.0);
            seconds.map(Some).ok_or_else(|| no(format!("{name} is not a time")))
        }
    };
    let (now, leeway) = (expect.now as f64, LEEWAY as f64);
    match time("exp")? {
        None => return Err(no("the token has no end")),
        Some(end) if now >= end + leeway => return Err(no("the token is over")),
        _ => {}
    }
    for claim in ["nbf", "iat"] {
        if time(claim)?.is_some_and(|start| start > now + leeway) {
            return Err(no("the token does not count yet"));
        }
    }
    Ok(claims)
}

#[cfg(test)]
pub(crate) fn key_name(key: &str) -> String {
    name(key)
}
