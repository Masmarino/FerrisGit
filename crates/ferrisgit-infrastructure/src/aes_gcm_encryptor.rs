use crate::error::infra;
use aes_gcm::aead::{Aead, Generate, Nonce, Payload};
use aes_gcm::{Aes256Gcm, KeyInit};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::secret_encryption::SecretEncryptorPort;

/// What a value bound to its context begins with. Those of earlier versions begin with their nonce.
const BOUND: &[u8] = b"fg2:";

const NONCE_BYTES: usize = 12;

pub struct AesGcmSecretEncryptor {
    cipher: Aes256Gcm,
    /// Only read with, until every value is encrypted again.
    previous: Option<Aes256Gcm>,
}

fn cipher(key: &[u8]) -> Aes256Gcm {
    Aes256Gcm::new_from_slice(key).expect("encryption key must be exactly 32 bytes")
}

/// `context` is `None` for a value of an earlier version, which isn't bound to anything.
fn open(cipher: &Aes256Gcm, sealed: &[u8], context: Option<&str>) -> Result<String, DomainError> {
    let too_short =
        || DomainError::Infrastructure("ciphertext too short to contain a nonce".to_string());
    let (nonce, encrypted) = sealed.split_at_checked(NONCE_BYTES).ok_or_else(too_short)?;
    let nonce = Nonce::<Aes256Gcm>::try_from(nonce).map_err(|_| too_short())?;
    let payload = Payload {
        msg: encrypted,
        aad: context.unwrap_or_default().as_bytes(),
    };
    String::from_utf8(cipher.decrypt(&nonce, payload).map_err(infra)?).map_err(infra)
}

impl AesGcmSecretEncryptor {
    /// Panics unless `key` is exactly 32 bytes (AES-256): a config error that should stop startup.
    pub fn new(key: &[u8]) -> Self {
        Self {
            cipher: cipher(key),
            previous: None,
        }
    }

    /// Also reads what `key` encrypted, while the key is being replaced.
    pub fn with_previous_key(self, key: &[u8]) -> Self {
        Self {
            previous: Some(cipher(key)),
            ..self
        }
    }

    /// `ciphertext` encrypted again with the current key and bound to `context`, `None` if it already is.
    pub fn renew(&self, ciphertext: &[u8], context: &str) -> Result<Option<Vec<u8>>, DomainError> {
        let current = ciphertext
            .strip_prefix(BOUND)
            .is_some_and(|sealed| open(&self.cipher, sealed, Some(context)).is_ok());
        if current {
            return Ok(None);
        }
        let plaintext = self.decrypt(ciphertext, context)?;
        self.encrypt(&plaintext, context).map(Some)
    }
}

impl SecretEncryptorPort for AesGcmSecretEncryptor {
    fn encrypt(&self, plaintext: &str, context: &str) -> Result<Vec<u8>, DomainError> {
        let nonce = Nonce::<Aes256Gcm>::generate();
        let payload = Payload {
            msg: plaintext.as_bytes(),
            aad: context.as_bytes(),
        };
        let ciphertext = self.cipher.encrypt(&nonce, payload).map_err(infra)?;
        Ok([BOUND, nonce.as_slice(), &ciphertext].concat())
    }

    fn decrypt(&self, ciphertext: &[u8], context: &str) -> Result<String, DomainError> {
        let mut outcome = Err(DomainError::Infrastructure(
            "ciphertext made with an unknown key".to_string(),
        ));
        for cipher in std::iter::once(&self.cipher).chain(&self.previous) {
            // A nonce could begin like a bound value, hence both readings. A bound value never opens as an unbound one: its
            // context is part of what is authenticated.
            outcome = match ciphertext.strip_prefix(BOUND) {
                Some(sealed) => open(cipher, sealed, Some(context)),
                None => open(cipher, ciphertext, None),
            }
            .or_else(|_| open(cipher, ciphertext, None));
            if outcome.is_ok() {
                break;
            }
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_encryptor() -> AesGcmSecretEncryptor {
        AesGcmSecretEncryptor::new(&[7u8; 32])
    }

    #[test]
    fn encrypting_then_decrypting_returns_the_original_plaintext() {
        let encryptor = test_encryptor();
        let ciphertext = encryptor.encrypt("super-secret-value", "a").unwrap();
        assert_eq!(
            encryptor.decrypt(&ciphertext, "a").unwrap(),
            "super-secret-value"
        );
    }

    #[test]
    fn the_same_plaintext_encrypted_twice_produces_different_ciphertext() {
        let encryptor = test_encryptor();
        let a = encryptor.encrypt("same-value", "a").unwrap();
        let b = encryptor.encrypt("same-value", "a").unwrap();
        assert_ne!(
            a, b,
            "a random nonce per encryption must prevent identical ciphertexts for identical plaintexts"
        );
    }

    #[test]
    fn decrypting_with_the_wrong_key_fails() {
        let encryptor_a = AesGcmSecretEncryptor::new(&[1u8; 32]);
        let encryptor_b = AesGcmSecretEncryptor::new(&[2u8; 32]);
        let ciphertext = encryptor_a.encrypt("secret", "a").unwrap();
        assert!(encryptor_b.decrypt(&ciphertext, "a").is_err());
    }

    // Blob from aes-gcm 0.10 with key [7; 32]: 12-byte nonce, then ciphertext and tag.
    // Secrets stored before an upgrade must stay readable.
    const BLOB_FROM_AES_GCM_0_10: &str = "0102030405060708090a0b0cc80998fb18c79149864c676ab8d1c22ca180cd5cc90c6c6c9c8856ec3caebeae6ebc";

    #[test]
    fn a_value_encrypted_by_the_previous_aes_gcm_version_still_decrypts() {
        let blob = hex::decode(BLOB_FROM_AES_GCM_0_10).unwrap();
        assert_eq!(
            test_encryptor().decrypt(&blob, "a").unwrap(),
            "super-secret-value"
        );
    }

    #[test]
    fn a_value_moved_to_another_place_is_refused() {
        let encryptor = test_encryptor();
        let ciphertext = encryptor.encrypt("secret", "repository 1").unwrap();
        assert!(encryptor.decrypt(&ciphertext, "repository 2").is_err());
        assert!(
            encryptor
                .decrypt(&ciphertext[BOUND.len()..], "repository 1")
                .is_err(),
            "nor can it pass for a value of an earlier version"
        );
    }

    #[test]
    fn a_replaced_key_still_reads_until_the_value_is_renewed() {
        let former = AesGcmSecretEncryptor::new(&[1u8; 32]);
        let ciphertext = former.encrypt("secret", "a").unwrap();
        let both = test_encryptor().with_previous_key(&[1u8; 32]);
        assert_eq!(both.decrypt(&ciphertext, "a").unwrap(), "secret");

        let renewed = both.renew(&ciphertext, "a").unwrap().unwrap();
        assert_eq!(test_encryptor().decrypt(&renewed, "a").unwrap(), "secret");
        assert!(both.renew(&renewed, "a").unwrap().is_none());

        let unbound = hex::decode(BLOB_FROM_AES_GCM_0_10).unwrap();
        assert!(both.renew(&unbound, "a").unwrap().is_some());
        assert!(test_encryptor().renew(&ciphertext, "a").is_err());
    }
}
