//! Passwords, as Argon2id (RFC 9106) in the usual text form, `$argon2id$v=19$m=19456,t=2,p=1$salt$hash`.
use crate::{random, Trouble};
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use std::sync::OnceLock;

/// 19 MiB, 2 rounds, 1 lane: the first choice of OWASP for a server that signs in many people.
const MEMORY: u32 = 19 * 1024;
const ROUNDS: u32 = 2;
const LANES: u32 = 1;
const SALT: usize = 16;

/// The most bytes of a password. A longer one only keeps the server busy.
pub const MAX_PASSWORD: usize = 1024;
/// A hash that asks for more than this was not made here, and checking it would stop the server.
const MOST_MEMORY: u32 = 256 * 1024;
const MOST_ROUNDS: u32 = 16;

fn argon() -> Argon2<'static> {
    let params = Params::new(MEMORY, ROUNDS, LANES, None).expect("the numbers above are allowed");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// The text to keep in place of the password. The same password gives another text each time.
pub fn hash(password: &str) -> Result<String, Trouble> {
    if password.is_empty() {
        return Err(Trouble("the password is empty".into()));
    }
    if password.len() > MAX_PASSWORD {
        return Err(Trouble(format!("the password is longer than {MAX_PASSWORD} bytes")));
    }
    let salt = random(SALT)?;
    let hash =
        argon().hash_password_with_salt(password.as_bytes(), &salt).map_err(|e| Trouble(format!("cannot hash the password: {e}")))?;
    Ok(hash.to_string())
}

/// Is this the password that `kept` was made from?
///
/// With an empty `kept`, for a name that nobody has, it does the same work and says no. So the time of an answer does not tell which names
/// exist. A text that is no hash is an error and not a no: something else was kept there.
pub fn check(password: &str, kept: &str) -> Result<bool, Trouble> {
    static NOBODY: OnceLock<String> = OnceLock::new();
    let nobody = kept.is_empty();
    let kept = if nobody {
        match NOBODY.get() {
            Some(text) => text.as_str(),
            None => {
                let text = hash(&crate::token()?)?;
                NOBODY.get_or_init(|| text)
            }
        }
    } else {
        kept
    };
    let parsed = PasswordHash::new(kept).map_err(|_| Trouble("this is not a hash that password_hash gave".into()))?;
    if parsed.algorithm.as_str() != "argon2id" {
        return Err(Trouble("only hashes of Argon2id are read".into()));
    }
    let params = Params::try_from(&parsed).map_err(|_| Trouble("the numbers in this hash are not those of Argon2".into()))?;
    if params.m_cost() > MOST_MEMORY || params.t_cost() > MOST_ROUNDS {
        return Err(Trouble("this hash asks for more work than password_hash ever does".into()));
    }
    // The work is done also for a password that is too long, up to the limit.
    let long = password.len() > MAX_PASSWORD;
    let read = &password.as_bytes()[..password.len().min(MAX_PASSWORD)];
    let fits = argon().verify_password(read, &parsed).is_ok();
    Ok(fits && !nobody && !long)
}
