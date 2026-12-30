use crate::error::DomainError;

/// Reversible encryption for values read back as plaintext later (CI variables), unlike the one-way
/// `PasswordHasherPort`. The implementation owns the key, callers never see it.
///
/// `context` says what the value is and whose, and decrypting takes the same: a value copied to another row, a secret of
/// one repository to another for example, is refused.
pub trait SecretEncryptorPort: Send + Sync {
    fn encrypt(&self, plaintext: &str, context: &str) -> Result<Vec<u8>, DomainError>;
    fn decrypt(&self, ciphertext: &[u8], context: &str) -> Result<String, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct IdentityEncryptor;
    impl SecretEncryptorPort for IdentityEncryptor {
        fn encrypt(&self, plaintext: &str, _context: &str) -> Result<Vec<u8>, DomainError> {
            Ok(plaintext.as_bytes().to_vec())
        }
        fn decrypt(&self, ciphertext: &[u8], _context: &str) -> Result<String, DomainError> {
            Ok(String::from_utf8(ciphertext.to_vec()).unwrap())
        }
    }

    #[test]
    fn a_port_implementation_round_trips_a_value() {
        let encryptor = IdentityEncryptor;
        let ciphertext = encryptor.encrypt("secret-value", "test").unwrap();
        assert_eq!(
            encryptor.decrypt(&ciphertext, "test").unwrap(),
            "secret-value"
        );
    }
}
