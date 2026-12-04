//! AES-128-GCM with the per-connection secret.
//!
//! An encrypted payload is: a 12-byte random IV, then the GCM ciphertext followed by its
//! 128-bit tag. This is the layout produced by Java's `AES/GCM/NoPadding`.

use aes_gcm::aead::rand_core::RngCore;
use aes_gcm::aead::{Aead, AeadCore, OsRng};
use aes_gcm::{Aes128Gcm, KeyInit, Nonce};

use crate::{Error, Result};

/// Size of the secret, in bytes.
pub const SECRET_SIZE: usize = 16;
/// Size of the IV, in bytes.
pub const IV_SIZE: usize = 12;
/// Size of the GCM tag, in bytes.
pub const TAG_SIZE: usize = 16;

/// The secret shared by a client and the voice server, with its expanded AES key.
#[derive(Clone)]
pub struct VoiceSecret {
    bytes: [u8; SECRET_SIZE],
    cipher: Aes128Gcm,
}

impl std::fmt::Debug for VoiceSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the key itself.
        f.write_str("VoiceSecret(..)")
    }
}

impl PartialEq for VoiceSecret {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for VoiceSecret {}

impl VoiceSecret {
    /// Wraps 16 secret bytes.
    pub fn from_bytes(bytes: [u8; SECRET_SIZE]) -> Self {
        let cipher = Aes128Gcm::new(&bytes.into());
        VoiceSecret { bytes, cipher }
    }

    /// A new random secret (server side).
    pub fn generate() -> Self {
        let mut bytes = [0u8; SECRET_SIZE];
        OsRng.fill_bytes(&mut bytes);
        Self::from_bytes(bytes)
    }

    /// The raw 16 bytes, as sent in `voicechat:secret`.
    pub fn as_bytes(&self) -> &[u8; SECRET_SIZE] {
        &self.bytes
    }

    /// Encrypts with a fresh random IV.
    pub fn encrypt(&self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let nonce = Aes128Gcm::generate_nonce(&mut OsRng);
        let mut iv = [0u8; IV_SIZE];
        iv.copy_from_slice(&nonce);
        self.encrypt_with_iv(iv, plaintext)
    }

    /// Encrypts with the given IV. Never reuse an IV with the same secret.
    pub fn encrypt_with_iv(&self, iv: [u8; IV_SIZE], plaintext: &[u8]) -> Result<Vec<u8>> {
        let sealed = self
            .cipher
            .encrypt(Nonce::from_slice(&iv), plaintext)
            .map_err(|_| Error::Crypto)?;
        let mut out = Vec::with_capacity(IV_SIZE + sealed.len());
        out.extend_from_slice(&iv);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// Decrypts `IV || ciphertext || tag`. Fails on a wrong key or tampered data.
    pub fn decrypt(&self, payload: &[u8]) -> Result<Vec<u8>> {
        if payload.len() < IV_SIZE + TAG_SIZE {
            return Err(Error::Crypto);
        }
        let (iv, sealed) = payload.split_at(IV_SIZE);
        self.cipher.decrypt(Nonce::from_slice(iv), sealed).map_err(|_| Error::Crypto)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn round_trip_and_tamper_detection() {
        let secret = VoiceSecret::generate();
        let sealed = secret.encrypt(b"hello voice").unwrap();
        assert_eq!(sealed.len(), IV_SIZE + 11 + TAG_SIZE);
        assert_eq!(secret.decrypt(&sealed).unwrap(), b"hello voice");

        let mut tampered = sealed.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert_eq!(secret.decrypt(&tampered), Err(Error::Crypto));

        let other = VoiceSecret::generate();
        assert_eq!(other.decrypt(&sealed), Err(Error::Crypto));
        assert_eq!(secret.decrypt(&sealed[..10]), Err(Error::Crypto));
    }

    #[test]
    fn matches_nist_gcm_test_vector() {
        // NIST GCM test case 2 (AES-128, zero key, zero IV, one zero block).
        let secret = VoiceSecret::from_bytes([0u8; 16]);
        let sealed = secret.encrypt_with_iv([0u8; 12], &[0u8; 16]).unwrap();
        let expected_ct = [
            0x03, 0x88, 0xda, 0xce, 0x60, 0xb6, 0xa3, 0x92, 0xf3, 0x28, 0xc2, 0xb9, 0x71, 0xb2, 0xfe, 0x78,
        ];
        let expected_tag = [
            0xab, 0x6e, 0x47, 0xd4, 0x2c, 0xec, 0x13, 0xbd, 0xf5, 0x3a, 0x67, 0xb2, 0x12, 0x57, 0xbd, 0xdf,
        ];
        assert_eq!(&sealed[12..28], &expected_ct);
        assert_eq!(&sealed[28..], &expected_tag);
    }
}
