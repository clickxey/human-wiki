//! Key derivation, key wrapping and recovery codes.
//!
//! The vault key is a random 256-bit key. It is never stored in the clear: each
//! unlock method (passphrase, recovery code) derives its own key-encryption key
//! with Argon2id and stores the vault key sealed with XChaCha20-Poly1305.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{Error, Result};

pub const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const RECOVERY_BYTES: usize = 20;
/// Crockford base32: no I, L, O or U, so codes are easy to read and type.
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A 256-bit secret key that is wiped from memory when dropped.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SecretKey([u8; KEY_LEN]);

impl SecretKey {
    pub fn random() -> Result<Self> {
        let mut bytes = [0u8; KEY_LEN];
        fill_random(&mut bytes)?;
        Ok(Self(bytes))
    }

    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// Lower-case hex, used for SQLCipher's raw-key syntax.
    pub fn to_hex(&self) -> Zeroizing<String> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = Zeroizing::new(String::with_capacity(KEY_LEN * 2));
        for b in self.0 {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
        out
    }
}

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretKey(..)")
    }
}

pub fn fill_random(buf: &mut [u8]) -> Result<()> {
    getrandom::fill(buf).map_err(|_| Error::Rng)
}

/// Argon2id cost parameters, stored next to each wrapped key so they can be
/// raised later without breaking old vaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl KdfParams {
    /// Default for passphrases: 64 MiB, 3 passes. Roughly 0.3–1 s on a laptop or phone.
    pub const PASSPHRASE: KdfParams = KdfParams {
        m_cost_kib: 64 * 1024,
        t_cost: 3,
        p_cost: 1,
    };
    /// Recovery codes already carry 160 bits of entropy, so a light setting is enough.
    pub const RECOVERY: KdfParams = KdfParams {
        m_cost_kib: 8 * 1024,
        t_cost: 1,
        p_cost: 1,
    };
    /// Deliberately weak; only for tests.
    pub const INSECURE_FOR_TESTS: KdfParams = KdfParams {
        m_cost_kib: 64,
        t_cost: 1,
        p_cost: 1,
    };
}

pub fn derive_key(secret: &[u8], salt: &[u8], params: KdfParams) -> Result<SecretKey> {
    let params = Params::new(
        params.m_cost_kib,
        params.t_cost,
        params.p_cost,
        Some(KEY_LEN),
    )
    .map_err(|_| Error::Crypto)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; KEY_LEN];
    argon
        .hash_password_into(secret, salt, &mut out)
        .map_err(|_| Error::Crypto)?;
    Ok(SecretKey(out))
}

/// Ciphertext plus nonce, base64-encoded for the JSON vault header.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sealed {
    pub nonce: String,
    pub ciphertext: String,
}

pub fn seal(key: &SecretKey, plaintext: &[u8], aad: &[u8]) -> Result<Sealed> {
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_bytes()).map_err(|_| Error::Crypto)?;
    let mut nonce = [0u8; NONCE_LEN];
    fill_random(&mut nonce)?;
    let xnonce = XNonce::try_from(&nonce[..]).map_err(|_| Error::Crypto)?;
    let ciphertext = cipher
        .encrypt(
            &xnonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| Error::Crypto)?;
    Ok(Sealed {
        nonce: B64.encode(nonce),
        ciphertext: B64.encode(ciphertext),
    })
}

/// Fails with [`Error::WrongSecret`] when the key is wrong or the data was tampered with.
pub fn open(key: &SecretKey, sealed: &Sealed, aad: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_bytes()).map_err(|_| Error::Crypto)?;
    let nonce = B64.decode(&sealed.nonce).map_err(|_| Error::Crypto)?;
    let xnonce = XNonce::try_from(&nonce[..]).map_err(|_| Error::Crypto)?;
    let ciphertext = B64.decode(&sealed.ciphertext).map_err(|_| Error::Crypto)?;
    cipher
        .decrypt(
            &xnonce,
            Payload {
                msg: &ciphertext,
                aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::WrongSecret)
}

pub fn random_salt() -> Result<String> {
    let mut salt = [0u8; 16];
    fill_random(&mut salt)?;
    Ok(B64.encode(salt))
}

pub fn decode_salt(salt: &str) -> Result<Vec<u8>> {
    B64.decode(salt).map_err(|_| Error::Crypto)
}

/// A new recovery code, e.g. `7Q3K-9MZT-...` (8 groups of 4 characters, 160 bits).
pub fn generate_recovery_code() -> Result<Zeroizing<String>> {
    let mut bytes = Zeroizing::new([0u8; RECOVERY_BYTES]);
    fill_random(bytes.as_mut())?;
    let mut out = Zeroizing::new(String::with_capacity(39));
    let mut acc: u32 = 0;
    let mut bits = 0;
    let mut written = 0;
    for &b in bytes.iter() {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            if written > 0 && written % 4 == 0 {
                out.push('-');
            }
            out.push(CROCKFORD[((acc >> bits) & 31) as usize] as char);
            written += 1;
        }
    }
    acc.zeroize();
    Ok(out)
}

/// Accepts lower case, missing dashes, spaces, and the look-alikes O→0, I/L→1.
pub fn normalize_recovery_code(input: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(32));
    for c in input.chars() {
        let c = c.to_ascii_uppercase();
        let c = match c {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_open_round_trip() {
        let key = SecretKey::random().unwrap();
        let sealed = seal(&key, b"hello", b"aad").unwrap();
        assert_eq!(&*open(&key, &sealed, b"aad").unwrap(), b"hello");
    }

    #[test]
    fn wrong_key_or_aad_is_rejected() {
        let key = SecretKey::random().unwrap();
        let other = SecretKey::random().unwrap();
        let sealed = seal(&key, b"hello", b"aad").unwrap();
        assert!(matches!(
            open(&other, &sealed, b"aad"),
            Err(Error::WrongSecret)
        ));
        assert!(matches!(
            open(&key, &sealed, b"other"),
            Err(Error::WrongSecret)
        ));
    }

    #[test]
    fn derive_key_is_deterministic() {
        let p = KdfParams::INSECURE_FOR_TESTS;
        let a = derive_key(b"pass", b"saltsaltsaltsalt", p).unwrap();
        let b = derive_key(b"pass", b"saltsaltsaltsalt", p).unwrap();
        let c = derive_key(b"pass2", b"saltsaltsaltsalt", p).unwrap();
        assert_eq!(a.as_bytes(), b.as_bytes());
        assert_ne!(a.as_bytes(), c.as_bytes());
    }

    #[test]
    fn recovery_code_format_and_normalisation() {
        let code = generate_recovery_code().unwrap();
        assert_eq!(code.len(), 39);
        assert_eq!(code.split('-').count(), 8);
        let typed = code.to_lowercase().replace('-', " ");
        assert_eq!(*normalize_recovery_code(&typed), code.replace('-', ""));
        assert_eq!(*normalize_recovery_code("oil-0"), "0110");
    }

    #[test]
    fn hex_encoding() {
        let key = SecretKey::from_bytes([0xab; KEY_LEN]);
        assert_eq!(key.to_hex().as_str(), "ab".repeat(KEY_LEN));
    }
}
