//! Signed tokens, and tokens that get new ones, for the builtins of an API. What counts is decided in `tanda-secure`. Here are the keys of
//! others, which come over the network and are kept for a while.
use crate::secure::{now, number, trouble};
use crate::{lock, net, text, wrong, LocalHost};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;
use tanda_core::value::{Key, Map};
use tanda_core::{Error, Value};
use tanda_secure::token::{self, Expect, No};
use tanda_secure::LONGEST;

type Json = serde_json::Value;

/// The keys of an issuer are asked for again after so many seconds.
pub(crate) const FRESH: u64 = 600;
/// A token with a key that is not known makes the server ask at most once in so many seconds. Anybody can send such tokens.
const PATIENCE: u64 = 60;
/// When the issuer does not answer, its last keys count for so long.
const STALE: u64 = 24 * 3600;
/// While the server waits for the keys, it answers nobody.
pub(crate) const WAIT: Duration = Duration::from_secs(5);
/// So many issuers are remembered. A program names them, and has a few.
const ISSUERS: usize = 32;

/// The public keys of one address
pub struct Keys {
    text: Arc<str>,
    came: u64,
    asked: u64,
}

#[cfg(test)]
impl Keys {
    pub fn earlier(&mut self, seconds: u64) {
        self.came -= seconds;
        self.asked -= seconds;
    }
}

pub type Issuers = HashMap<String, Keys>;

pub(crate) fn bad(msg: impl Into<String>) -> Error {
    Error::new("R001", msg)
}

/// Claims are texts, numbers, booleans, lists and maps. A field that is None is left out.
fn claim(value: &Value) -> Result<Option<Json>, Error> {
    Ok(Some(match value {
        Value::None => return Ok(None),
        Value::Some(value) => return claim(value),
        Value::Null => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Int(n) => Json::from(*n),
        Value::Float(x) if x.is_finite() => Json::from(*x),
        Value::Str(text) => Json::from(&**text),
        Value::List(items) => Json::Array(items.iter().map(|item| Ok(claim(item)?.unwrap_or(Json::Null))).collect::<Result<_, Error>>()?),
        Value::Map(map) => {
            let mut out = serde_json::Map::new();
            for (key, value) in map.iter() {
                let Value::Str(name) = &key.0 else { return Err(bad("the names of claims are texts")) };
                out.extend(claim(value)?.map(|value| (name.to_string(), value)));
            }
            Json::Object(out)
        }
        Value::Record(record) => {
            let mut out = serde_json::Map::new();
            for (name, value) in record.names.iter().zip(&record.fields) {
                out.extend(claim(value)?.map(|value| (name.to_string(), value)));
            }
            Json::Object(out)
        }
        _ => return Err(bad("claims are texts, numbers, true or false, lists, and maps or structs of them")),
    }))
}

/// Data of type Json, as the builtins that read it make it
fn value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => n.as_i64().map_or_else(|| Value::Float(n.as_f64().unwrap_or(f64::MAX)), Value::Int),
        Json::String(text) => Value::str(text),
        Json::Array(items) => Value::list(items.iter().map(value).collect()),
        Json::Object(map) => Value::Map(Arc::new(map.iter().map(|(name, json)| (Key(Value::str(name)), value(json))).collect::<Map>())),
    }
}

pub(crate) fn answer(found: Result<Json, No>) -> Value {
    match found {
        Ok(claims) => Value::Ok(Arc::new(value(&claims))),
        Err(why) => Value::Err(Arc::new(Value::str(why.to_string()))),
    }
}

/// Whoever can change the keys on their way can sign everything. Only this computer needs no protection for that.
pub(crate) fn protected(address: &str) -> Result<(), Error> {
    let url = net::parse(address)?;
    let (host, _) = net::place(&url)?;
    let own = host == "localhost" || host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    if url.scheme() != "https" && !own {
        return Err(bad(format!("{address} is not https, so anybody on the way could change what comes from it")));
    }
    Ok(())
}

/// How long something lasts, from the arguments
fn lasts(args: &[Value], i: usize, what: &str) -> Result<u64, Error> {
    let seconds = number(args, i)?;
    if !(1..=LONGEST as i64).contains(&seconds) {
        return Err(bad(format!("{what} lasts 1 to {LONGEST} seconds, and not {seconds}")));
    }
    Ok(seconds as u64)
}

impl LocalHost {
    pub fn tokens(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        match name {
            "jwt_sign" => {
                let Some(Json::Object(claims)) = claim(args.first().ok_or_else(wrong)?)? else {
                    return Err(bad("the claims of a token are a map or a struct"));
                };
                let seconds = lasts(args, 2, "a token")?;
                token::sign(claims, text(args, 1)?, seconds, now()).map(Value::str).map_err(trouble)
            }
            "jwt_check" => {
                let Some(Value::List(keys)) = args.get(1) else { return Err(wrong()) };
                let keys = keys.iter().map(|key| if let Value::Str(key) = key { Ok(&**key) } else { Err(wrong()) });
                let keys = keys.collect::<Result<Vec<&str>, Error>>()?;
                // A program that forgot a key would refuse everybody, and one with a weak key would take in anybody. Neither is about the token.
                token::usable(&keys).map_err(trouble)?;
                Ok(answer(token::check(text(args, 0)?, &keys, expected(args)?)))
            }
            "jwt_from" => {
                let expect = expected(args)?;
                self.signed_elsewhere(text(args, 0)?, text(args, 1)?, expect).map(answer)
            }
            "refresh_start" => {
                let Some(Value::Map(data)) = args.first() else { return Err(wrong()) };
                self.small(data)?;
                let seconds = lasts(args, 1, "a token")?;
                lock(&self.visitors.refresh).start(data.clone(), seconds, now()).map(Value::str).map_err(trouble)
            }
            "refresh_next" => {
                let next = lock(&self.visitors.refresh).next(text(args, 0)?, now()).map_err(trouble)?;
                Ok(next.map_or(Value::None, |(token, data)| Value::some(Value::Tuple(Arc::new(vec![Value::str(token), Value::Map(data)])))))
            }
            "refresh_end" => Ok(Value::Bool(lock(&self.visitors.refresh).end(text(args, 0)?))),
            _ => Err(wrong()),
        }
    }

    /// The claims of a token that somebody else signed with one of the keys at this address
    pub(crate) fn signed_elsewhere(&self, token: &str, address: &str, expect: Expect) -> Result<Result<Json, No>, Error> {
        protected(address)?;
        let keys = self.keys_of(address, FRESH)?;
        let found = token::check_public(token, &keys, expect);
        if found != Err(No::UnknownKey) {
            return Ok(found);
        }
        // The issuer may have changed its keys since.
        let newer = self.keys_of(address, PATIENCE)?;
        Ok(if newer == keys { found } else { token::check_public(token, &newer, expect) })
    }

    /// The keys at this address, or another public document of an issuer, asked for not longer than `age` seconds ago
    pub(crate) fn keys_of(&self, address: &str, age: u64) -> Result<Arc<str>, Error> {
        let now = now();
        let known = lock(&self.visitors.issuers).get(address).map(|keys| (keys.text.clone(), keys.came, keys.asked));
        if let Some((text, came, asked)) = &known {
            // An issuer that does not answer is not asked for every visitor.
            if now.saturating_sub(*came) < age || now.saturating_sub(*asked) < PATIENCE {
                return Ok(text.clone());
            }
        }
        let ask = net::Ask { method: net::Method::GET, body: None, headers: &[], any_status: false, only_here: false };
        match (self.http_within(address, ask, WAIT), known) {
            (Ok(resp), _) => {
                let text: Arc<str> = resp.body.into();
                let mut issuers = lock(&self.visitors.issuers);
                if issuers.len() >= ISSUERS && !issuers.contains_key(address) {
                    issuers.clear();
                }
                issuers.insert(address.into(), Keys { text: text.clone(), came: now, asked: now });
                Ok(text)
            }
            // R013 is the network. That the program may not go there is for whoever runs it to know.
            (Err(e), Some((text, came, _))) if e.code == "R013" && now.saturating_sub(came) < STALE => {
                if let Some(keys) = lock(&self.visitors.issuers).get_mut(address) {
                    keys.asked = now;
                }
                Ok(text)
            }
            (Err(e), _) => Err(e),
        }
    }
}

/// The issuer and the audience are the last two arguments.
fn expected(args: &[Value]) -> Result<Expect<'_>, Error> {
    let (issuer, audience) = (text(args, 2)?, text(args, 3)?);
    if issuer.is_empty() || audience.is_empty() {
        return Err(bad("say who makes the tokens and for whom they are: without that, a token for another program would count here"));
    }
    Ok(Expect { issuer, audience, now: now() })
}
