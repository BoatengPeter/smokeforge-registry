//! Encryption of the TOTP secrets in the database.

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, Generate, Payload},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

use crate::error::AppError;

/// Marks an encrypted value and its format. Base32 has no colon, so a readable
/// secret never looks like one.
const PREFIX: &str = "enc:v1:";
/// Keeps this key apart from other uses of the same setting.
const KEY_CONTEXT: &[u8] = b"smokeforge totp secret v1";
const NONCE_BYTES: usize = 12;

/// AES-256-GCM with a key derived from `TOTP_ENCRYPTION_KEY`. Each value is bound
/// to its user, so a copy in another user's row cannot be read.
pub struct SecretCipher(Aes256Gcm);

impl SecretCipher {
    pub fn new(key: &str) -> Self {
        let mut derived = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key.as_bytes())
            .expect("HMAC takes keys of any length");
        derived.update(KEY_CONTEXT);
        let derived = derived.finalize().into_bytes();
        let cipher = <Aes256Gcm as aes_gcm::KeyInit>::new_from_slice(&derived)
            .expect("SHA-256 gives 32 bytes");

        Self(cipher)
    }

    /// Returns the prefix and the base64 of the nonce, the ciphertext, and the tag.
    pub fn encrypt(&self, user_id: Uuid, secret: &str) -> Result<String, AppError> {
        let nonce = Nonce::generate();
        let payload = Payload {
            msg: secret.as_bytes(),
            aad: user_id.as_bytes(),
        };
        let sealed = self
            .0
            .encrypt(&nonce, payload)
            .map_err(|_| AppError::internal("could not encrypt the TOTP secret"))?;

        Ok(format!(
            "{PREFIX}{}",
            STANDARD.encode([nonce.as_slice(), &sealed].concat())
        ))
    }

    /// Reads a stored secret. One from before encryption existed is returned as it
    /// is, until `make db-migrate` encrypts it.
    pub fn decrypt(&self, user_id: Uuid, stored: &str) -> Result<String, AppError> {
        let Some(encoded) = stored.strip_prefix(PREFIX) else {
            return Ok(stored.to_owned());
        };

        self.open(user_id, encoded)
            .ok_or_else(|| AppError::internal("could not decrypt the TOTP secret"))
    }

    fn open(&self, user_id: Uuid, encoded: &str) -> Option<String> {
        let bytes = STANDARD.decode(encoded).ok()?;
        let (nonce, sealed) = bytes.split_at_checked(NONCE_BYTES)?;
        let payload = Payload {
            msg: sealed,
            aad: user_id.as_bytes(),
        };
        let nonce = Nonce::try_from(nonce).ok()?;
        let secret = self.0.decrypt(&nonce, payload).ok()?;

        String::from_utf8(secret).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "0123456789abcdef0123456789abcdef";
    const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[test]
    fn round_trip_with_a_new_nonce_each_time() {
        let cipher = SecretCipher::new(KEY);
        let user = Uuid::new_v4();
        let stored = cipher.encrypt(user, SECRET).unwrap();

        assert!(stored.starts_with(PREFIX));
        assert!(!stored.contains(SECRET));
        assert_ne!(stored, cipher.encrypt(user, SECRET).unwrap());
        assert_eq!(cipher.decrypt(user, &stored).unwrap(), SECRET);
    }

    #[test]
    fn a_secret_from_before_encryption_is_readable() {
        let cipher = SecretCipher::new(KEY);
        assert_eq!(cipher.decrypt(Uuid::new_v4(), SECRET).unwrap(), SECRET);
    }

    #[test]
    fn another_key_or_user_or_a_damaged_value_is_refused() {
        let cipher = SecretCipher::new(KEY);
        let user = Uuid::new_v4();
        let stored = cipher.encrypt(user, SECRET).unwrap();
        let other = SecretCipher::new("another-key-another-key-another-key");

        assert!(other.decrypt(user, &stored).is_err());
        assert!(cipher.decrypt(Uuid::new_v4(), &stored).is_err());
        for damaged in [&stored[..stored.len() - 8], "enc:v1:?", PREFIX] {
            assert!(cipher.decrypt(user, damaged).is_err(), "{damaged}");
        }
    }
}
