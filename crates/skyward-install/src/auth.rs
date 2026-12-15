//! Who the computer is, as adb says over a network, where the cable is not
//! there to say it: the phone sends a token, the computer signs it with its
//! own key, and the phone takes it only from a key the screen allowed.
//!
//! As adbd does: a key is RSA, 2048 bits, sent as Android writes it
//! (`android_pubkey`), and the token is signed as though it were a SHA-1
//! digest, with PKCS#1 v1.5.

use base64::Engine;
use rsa::{BigUint, Pkcs1v15Sign, RsaPublicKey};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::fmt;
use std::io;

/// AUTH's first argument: what its payload is.
pub const TOKEN: u32 = 1;
pub const SIGNATURE: u32 = 2;
pub const PUBLIC_KEY: u32 = 3;

/// How long the token is: as long as a SHA-1 digest, which it is signed as.
pub const TOKEN_LEN: usize = 20;

/// A key as Android writes it: the number of 32-bit words in the modulus,
/// a value its verifier precomputes, the modulus and R² mod N, both
/// little-endian, and the exponent.
const WORDS: usize = 64;
const MODULUS_LEN: usize = WORDS * 4;
const KEY_LEN: usize = 4 + 4 + MODULUS_LEN + MODULUS_LEN + 4;

/// A computer's key, as it sent it.
#[derive(Clone)]
pub struct Key {
    key: RsaPublicKey,
    /// The key as sent, base64 decoded, which its fingerprint is of.
    raw: Vec<u8>,
    /// What follows the key: who made it, `user@host`, as adb writes it.
    pub name: String,
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({} {})", self.fingerprint(), self.name)
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        self.raw == other.raw
    }
}

impl Key {
    /// Read a key from what an AUTH carrying one says: base64, a space and
    /// a name, and a NUL at the end.
    pub fn parse(payload: &[u8]) -> io::Result<Key> {
        let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, format!("the computer's key {why}"));
        let text = payload.strip_suffix(b"\0").unwrap_or(payload);
        let text = std::str::from_utf8(text).map_err(|_| bad("is not text"))?;
        let (encoded, name) = text.split_once(' ').unwrap_or((text, ""));
        let raw = base64::engine::general_purpose::STANDARD.decode(encoded.trim()).map_err(|_| bad("is not base64"))?;
        if raw.len() != KEY_LEN {
            return Err(bad(&format!("is {} bytes, where a 2048-bit key is {KEY_LEN}", raw.len())));
        }
        let word = |at: usize| u32::from_le_bytes(raw[at..at + 4].try_into().expect("four bytes"));
        if word(0) as usize != WORDS {
            return Err(bad(&format!("has {} words, where a 2048-bit key has {WORDS}", word(0))));
        }
        let modulus = BigUint::from_bytes_le(&raw[8..8 + MODULUS_LEN]);
        let exponent = BigUint::from(word(8 + 2 * MODULUS_LEN));
        let key = RsaPublicKey::new(modulus, exponent).map_err(|e| bad(&format!("is not an RSA key: {e}")))?;
        Ok(Key { key, raw, name: name.trim().to_string() })
    }

    /// Whether `signature` is this key's of `token`.
    pub fn signed(&self, token: &[u8], signature: &[u8]) -> bool {
        token.len() == TOKEN_LEN && self.key.verify(Pkcs1v15Sign::new::<Sha1>(), token, signature).is_ok()
    }

    /// What the screen shows of the key for it to be told apart: the first
    /// bytes of the SHA-256 of the key as sent, in hex pairs.
    pub fn fingerprint(&self) -> String {
        let digest = Sha256::digest(&self.raw);
        digest[..12].iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
    }
}

/// A fresh token, from the kernel's random numbers.
pub fn token() -> io::Result<[u8; TOKEN_LEN]> {
    let mut token = [0u8; TOKEN_LEN];
    let mut filled = 0;
    while filled < TOKEN_LEN {
        let n = unsafe { libc::getrandom(token[filled..].as_mut_ptr().cast(), TOKEN_LEN - filled, 0) };
        if n < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        filled += n as usize;
    }
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with `adb keygen` and signed with `openssl pkeyutl -sign
    /// -pkeyopt digest:sha1`, as adb signs; a throwaway key.
    const PUBLIC: &str = include_str!("../tests/auth/key.pub");
    const TOKEN_HEX: &str = "736b79776172642d617574682d746573742d746f";
    const SIGNED: &str = include_str!("../tests/auth/signature.b64");
    const SIGNED_BY_ANOTHER: &str = include_str!("../tests/auth/other-signature.b64");

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
    }

    fn b64(text: &str) -> Vec<u8> {
        base64::engine::general_purpose::STANDARD.decode(text.trim()).unwrap()
    }

    #[test]
    fn a_token_signed_by_the_key_is_taken_and_one_signed_by_another_is_not() {
        let mut sent = PUBLIC.trim().as_bytes().to_vec();
        sent.push(0);
        let key = Key::parse(&sent).unwrap();
        assert!(!key.name.is_empty(), "adb names who made the key");
        let token = hex(TOKEN_HEX);
        assert!(key.signed(&token, &b64(SIGNED)));
        assert!(!key.signed(&token, &b64(SIGNED_BY_ANOTHER)));
        let mut changed = token.clone();
        changed[0] ^= 1;
        assert!(!key.signed(&changed, &b64(SIGNED)), "another token");
        assert!(!key.signed(&token[..19], &b64(SIGNED)), "a token cut short");
    }

    #[test]
    fn a_key_is_told_apart_by_its_fingerprint_and_a_broken_one_is_refused() {
        let key = Key::parse(PUBLIC.trim().as_bytes()).unwrap();
        let fingerprint = key.fingerprint();
        assert_eq!(fingerprint.len(), 12 * 3 - 1, "{fingerprint}");
        assert_eq!(Key::parse(PUBLIC.trim().as_bytes()).unwrap(), key);
        assert!(Key::parse(b"not a key").is_err());
        let short = base64::engine::general_purpose::STANDARD.encode([0u8; 100]);
        assert!(Key::parse(short.as_bytes()).is_err());
    }

    #[test]
    fn tokens_differ() {
        assert_ne!(token().unwrap(), token().unwrap());
    }
}
