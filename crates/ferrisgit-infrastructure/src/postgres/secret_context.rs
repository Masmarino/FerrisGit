//! What each encrypted value of the database is bound to, and encrypting them all again.

use ferrisgit_domain::error::DomainError;
use sqlx::PgPool;
use uuid::Uuid;

use crate::aes_gcm_encryptor::AesGcmSecretEncryptor;
use crate::error::infra;

pub(super) const SMTP: &str = "smtp-password";

pub(super) fn totp(user_id: Uuid) -> String {
    format!("totp:{user_id}")
}

pub(super) fn webhook(id: Uuid) -> String {
    format!("webhook:{id}")
}

pub(super) fn push_mirror(id: Uuid) -> String {
    format!("push-mirror:{id}")
}

pub(super) fn ci_variable(repository_id: Uuid, key: &str) -> String {
    format!("ci-variable:{repository_id}:{key}")
}

/// Table, column, key, and the context as the functions above write it.
const ENCRYPTED: [(&str, &str, &str, &str); 6] = [
    (
        "smtp_settings",
        "encrypted_password",
        "id",
        "'smtp-password'",
    ),
    (
        "totp_credentials",
        "encrypted_secret",
        "user_id",
        "'totp:' || user_id",
    ),
    ("webhooks", "secret_ciphertext", "id", "'webhook:' || id"),
    (
        "push_mirrors",
        "password_encrypted",
        "id",
        "'push-mirror:' || id",
    ),
    (
        "repository_ci_variables",
        "encrypted_value",
        "id",
        "'ci-variable:' || repository_id || ':' || key",
    ),
    (
        "former_ci_secrets",
        "encrypted_value",
        "id",
        "'ci-variable:' || repository_id || ':' || key",
    ),
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RenewedSecrets {
    pub renewed: u64,
    /// Those neither key reads: they are left as they are.
    pub unreadable: u64,
}

/// Encrypts again, with the current key and bound to their row, the values that aren't: after the key was replaced, or an
/// upgrade from a version that didn't bind them.
pub async fn renew_secrets(
    pool: &PgPool,
    encryptor: &AesGcmSecretEncryptor,
) -> Result<RenewedSecrets, DomainError> {
    let mut outcome = RenewedSecrets::default();
    for (table, column, key, context) in ENCRYPTED {
        let read = format!(
            "SELECT {key}::text, {context}, {column} FROM {table} WHERE {column} IS NOT NULL"
        );
        let rows: Vec<(String, String, Vec<u8>)> = sqlx::query_as(sqlx::AssertSqlSafe(read))
            .fetch_all(pool)
            .await
            .map_err(infra)?;
        let write =
            format!("UPDATE {table} SET {column} = $1 WHERE {key}::text = $2 AND {column} = $3");
        for (id, context, former) in rows {
            match encryptor.renew(&former, &context) {
                Ok(None) => {}
                Ok(Some(renewed)) => {
                    // Somebody may have changed the value since.
                    let updated = sqlx::query(sqlx::AssertSqlSafe(write.clone()))
                        .bind(renewed)
                        .bind(id)
                        .bind(former)
                        .execute(pool)
                        .await
                        .map_err(infra)?;
                    outcome.renewed += updated.rows_affected();
                }
                Err(_) => outcome.unreadable += 1,
            }
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::postgres::push_mirror_store::PostgresPushMirrorStore;
    use crate::postgres::repository_settings_store::PostgresRepositorySettingsStore;
    use crate::postgres::smtp_settings_store::PostgresSmtpSettingsStore;
    use crate::postgres::test_support::seed_owned_repository;
    use crate::postgres::totp_credential_store::PostgresTotpCredentialStore;
    use crate::postgres::webhook_store::PostgresWebhookStore;
    use ferrisgit_domain::email::{SmtpSecurity, SmtpSettings, SmtpSettingsPort};
    use ferrisgit_domain::mfa::{TotpCredential, TotpCredentialPort};
    use ferrisgit_domain::push_mirror::{PushMirrorFields, PushMirrorStorePort, SecretChange};
    use ferrisgit_domain::settings::RepositorySettingsStorePort;
    use ferrisgit_domain::webhook::{NewWebhook, WebhookStorePort};

    /// One value in each table, written by the stores themselves: `renew_secrets` has to agree with each on the context.
    #[sqlx::test(migrations = "../../migrations")]
    async fn replacing_the_key_renews_every_secret_and_each_store_still_reads_its_own(
        pool: PgPool,
    ) {
        let (owner, repository_id) = seed_owned_repository(&pool, "florian").await;
        let former = Arc::new(AesGcmSecretEncryptor::new(&[1u8; 32]));
        let settings = PostgresRepositorySettingsStore::new(pool.clone(), former.clone());
        for value in ["first", "second"] {
            settings
                .set_ci_secret(repository_id, "API_KEY", value, None)
                .await
                .unwrap();
        }
        let webhook = PostgresWebhookStore::new(pool.clone(), former.clone())
            .create(NewWebhook {
                repository_id,
                url: "https://example.com".to_string(),
                secret_plaintext: "hook".to_string(),
                events: vec![],
            })
            .await
            .unwrap();
        let mirror = PostgresPushMirrorStore::new(pool.clone(), former.clone())
            .create(repository_id, mirror_fields())
            .await
            .unwrap();
        PostgresTotpCredentialStore::new(pool.clone(), former.clone())
            .upsert(&TotpCredential {
                user_id: owner,
                secret: "totp".to_string(),
                confirmed: true,
                last_used_step: None,
                created_at: chrono::Utc::now(),
            })
            .await
            .unwrap();
        PostgresSmtpSettingsStore::new(pool.clone(), former.clone())
            .save(&smtp())
            .await
            .unwrap();
        let nothing = RenewedSecrets::default();
        assert_eq!(renew_secrets(&pool, &former).await.unwrap(), nothing);

        let alone = AesGcmSecretEncryptor::new(&[2u8; 32]);
        let lost = renew_secrets(&pool, &alone).await.unwrap();
        assert_eq!((lost.renewed, lost.unreadable), (0, 6));

        let both = AesGcmSecretEncryptor::new(&[2u8; 32]).with_previous_key(&[1u8; 32]);
        let renewed = renew_secrets(&pool, &both).await.unwrap();
        assert_eq!((renewed.renewed, renewed.unreadable), (6, 0));
        assert_eq!(renew_secrets(&pool, &alone).await.unwrap(), nothing);

        let current = Arc::new(alone);
        let settings = PostgresRepositorySettingsStore::new(pool.clone(), current.clone());
        let variables = settings
            .resolve_ci_variables_plaintext(repository_id)
            .await
            .unwrap();
        assert_eq!(variables["API_KEY"], "second");
        assert_eq!(
            settings.former_masked_values(repository_id).await.unwrap(),
            ["first"]
        );
        let webhooks = PostgresWebhookStore::new(pool.clone(), current.clone());
        let secret = webhooks.resolve_secret_plaintext(webhook.id).await.unwrap();
        assert_eq!(secret, "hook");
        let mirrors = PostgresPushMirrorStore::new(pool.clone(), current.clone());
        let password = mirrors.password(mirror.id).await.unwrap();
        assert_eq!(password.as_deref(), Some("mirror"));
        let totp = PostgresTotpCredentialStore::new(pool.clone(), current.clone());
        assert_eq!(totp.get(owner).await.unwrap().unwrap().secret, "totp");
        let smtp = PostgresSmtpSettingsStore::new(pool, current);
        let password = smtp.get().await.unwrap().unwrap().password;
        assert_eq!(password.as_deref(), Some("mail"));
    }

    fn mirror_fields() -> PushMirrorFields {
        PushMirrorFields {
            url: "https://example.com/a.git".to_string(),
            username: Some("me".to_string()),
            password: SecretChange::Set("mirror".to_string()),
            branches: vec![],
            tags: vec![],
            releases_only: false,
            force_push: false,
            active: true,
        }
    }

    fn smtp() -> SmtpSettings {
        SmtpSettings {
            host: "mail.example.com".to_string(),
            port: 587,
            security: SmtpSecurity::StartTls,
            username: "me".to_string(),
            password: Some("mail".to_string()),
            from_address: "git@example.com".to_string(),
            from_name: "FerrisGit".to_string(),
        }
    }
}
