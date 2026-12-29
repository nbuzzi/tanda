//! Passwords. SCRAM (RFC 5802 and 7677) proves on both sides that they know it, and never sends it.
use super::stream::network;
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use tanda_core::Error;

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    // A key of any length is fine for HMAC.
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key) else { return [0; 32] };
    parts.iter().for_each(|part| mac.update(part));
    mac.finalize().into_bytes().into()
}

/// The answer to the oldest way that is still in use
pub fn md5(user: &str, password: &str, salt: &[u8]) -> String {
    let hex = |parts: &[&[u8]]| {
        let mut md5 = md5::Md5::new();
        parts.iter().for_each(|part| md5.update(part));
        md5.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    format!("md5{}", hex(&[hex(&[password.as_bytes(), user.as_bytes()]).as_bytes(), salt]))
}

pub struct Scram {
    password: String,
    nonce: String,
    /// What the server has to say at the end
    server: Option<[u8; 32]>,
}

/// More rounds than this only serve to keep somebody busy.
const MOST_ROUNDS: u32 = 10_000_000;

impl Scram {
    pub fn new(password: &str) -> Result<Scram, Error> {
        let mut random = [0; 18];
        getrandom::fill(&mut random).map_err(|_| network("the system gives no random numbers"))?;
        Ok(Scram { password: password.to_string(), nonce: STANDARD.encode(random), server: None })
    }

    pub fn first(&self) -> String {
        format!("n,,n=,r={}", self.nonce)
    }

    /// Answers what the server sent.
    pub fn answer(&mut self, server: &str) -> Result<String, Error> {
        let bad = || network("the database does not log in as SCRAM says");
        let part = |name: &str| server.split(',').find_map(|p| p.strip_prefix(name)).ok_or_else(bad);
        let (nonce, salt, rounds) = (part("r=")?, STANDARD.decode(part("s=")?).map_err(|_| bad())?, part("i=")?);
        let rounds: u32 = rounds.parse().ok().filter(|n| (1..=MOST_ROUNDS).contains(n)).ok_or_else(bad)?;
        // The server has added to ours, so no old conversation can be played again.
        if !nonce.starts_with(&self.nonce) || nonce.len() <= self.nonce.len() {
            return Err(bad());
        }
        let salted: [u8; 32] = pbkdf2::pbkdf2_hmac_array::<Sha256, 32>(self.password.as_bytes(), &salt, rounds);
        let client = hmac(&salted, &[b"Client Key"]);
        let last = format!("c=biws,r={nonce}");
        let said = format!("n=,r={},{server},{last}", self.nonce);
        let signature = hmac(&Sha256::digest(client), &[said.as_bytes()]);
        let proof: Vec<u8> = client.iter().zip(signature).map(|(a, b)| a ^ b).collect();
        self.server = Some(hmac(&hmac(&salted, &[b"Server Key"]), &[said.as_bytes()]));
        Ok(format!("{last},p={}", STANDARD.encode(proof)))
    }

    /// Does the server know the password too?
    pub fn check(&self, last: &str) -> Result<(), Error> {
        let proof = last.strip_prefix("v=").and_then(|v| STANDARD.decode(v.split(',').next().unwrap_or("")).ok());
        match (proof, self.server) {
            (Some(proof), Some(server)) if proof == server => Ok(()),
            _ => Err(network("the database does not prove that it knows the password: it may be another one")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_in_the_standard() {
        // RFC 7677, section 3, with the user in the first message left out as PostgreSQL does. The proof is computed with another program.
        let mut s = Scram { password: "pencil".into(), nonce: "rOprNGfwEbeRWgbNEkqO".into(), server: None };
        let server = "r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096";
        let answer = s.answer(server).unwrap();
        assert!(answer.starts_with("c=biws,r=rOprNGfwEbeRWgbNEkqO%hvYDpWUa2RaTCAfuxFIlj)hNlF$k0,p="));
        assert!(s.check("v=AAAA").is_err() && s.check("e=other-error").is_err());
        for wrong in
            ["", "r=other,s=W22ZaJ0SNY7soEsUEjb6gQ==,i=4096", "r=rOprNGfwEbeRWgbNEkqO,s=AA==,i=1", "r=rOprNGfwEbeRWgbNEkqOx,s=AA==,i=0"]
        {
            assert!(s.answer(wrong).is_err(), "{wrong}");
        }
        assert_eq!(md5("md5_user", "password", &[0x2a, 0x3d, 0x8f, 0xe0]), "md562af4dd09bbb41884907a838a3233294");
    }
}
