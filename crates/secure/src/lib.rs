//! What a server needs to protect its users: random values, passwords, codes that prove who wrote something, sessions, and limits on how
//! often something may be tried.
//!
//! No algorithm is written here (decision 010): random numbers, SHA-256 and HMAC come from AWS-LC, which TLS uses in this program too, and
//! Argon2 from RustCrypto. This crate decides how they are used: sizes, strength, what is kept and for how long. It knows nothing of the
//! language and nothing of HTTP. Times come in as arguments, in seconds, so a test needs no clock.
#![forbid(unsafe_code)]
mod limit;
mod password;
mod refresh;
mod session;
pub mod token;

pub use limit::Limits;
pub use password::{check as check_password, hash as hash_password, MAX_PASSWORD};
pub use refresh::Refresh;
pub use session::{Change, Sessions, LONGEST};

use aws_lc_rs::{constant_time, digest, hmac, rand};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

/// Bytes of a token: more than anybody can try.
const TOKEN: usize = 32;

/// Why something could not be done. It never says anything about the secret itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble(pub String);

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Bytes that nobody can guess, from the generator of the library, which the system seeds.
pub fn random(size: usize) -> Result<Vec<u8>, Trouble> {
    let mut out = vec![0; size];
    rand::fill(&mut out).map_err(|_| Trouble("the system gives no random numbers".into()))?;
    Ok(out)
}

/// A text of 43 letters, digits, `-` and `_`, from 32 random bytes. It can stand in an address and in a cookie as it is.
pub fn token() -> Result<String, Trouble> {
    random(TOKEN).map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
}

/// What the service that signs people in gets to see of a secret, and later compares with the secret itself (PKCE with S256, RFC 7636).
pub fn challenge(secret: &str) -> String {
    URL_SAFE_NO_PAD.encode(hash(secret.as_bytes()))
}

/// For the header `Authorization: Basic`
pub fn base64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

/// HMAC with SHA-256 (RFC 2104).
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), data).as_ref().to_vec()
}

/// Compares two secrets in a time that does not tell where they differ. Texts of different lengths are compared by their hash, so the
/// length does not show either.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    constant_time::verify_slices_are_equal(&hash(a), &hash(b)).is_ok()
}

pub(crate) fn hash(data: &[u8]) -> [u8; 32] {
    digest::digest(&digest::SHA256, data).as_ref().try_into().expect("SHA-256 has 32 bytes")
}

#[cfg(test)]
mod tests;
