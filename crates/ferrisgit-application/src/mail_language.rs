//! Which language a mail is written in. A language that can't be read never holds a mail up: the next best one is used.

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::language::Language;
use ferrisgit_domain::user::UserRepositoryPort;
use uuid::Uuid;

/// For a mail caused by what `user_id` is doing right now: the language they chose, else the one of the page they act
/// from (`requested`), else the last one they used.
pub async fn language_of_actor(
    users: &dyn UserRepositoryPort,
    user_id: Uuid,
    requested: Option<Language>,
) -> Language {
    if let Some(language) = read(users.language(user_id).await).or(requested) {
        return language;
    }
    read(users.last_language(user_id).await).unwrap_or(Language::FALLBACK)
}

/// For a mail to `user_id` caused by someone else, an administrator: the language they chose, else the last one they
/// used. If neither is known, the administrator's, who is likely to share it (`requested`).
pub async fn language_of_recipient(
    users: &dyn UserRepositoryPort,
    user_id: Uuid,
    requested: Option<Language>,
) -> Language {
    if let Some(language) = read(users.language(user_id).await) {
        return language;
    }
    read(users.last_language(user_id).await)
        .or(requested)
        .unwrap_or(Language::FALLBACK)
}

fn read(language: Result<Option<Language>, DomainError>) -> Option<Language> {
    language.unwrap_or_else(|error| {
        tracing::warn!(%error, "could not read the language of an account");
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeUsers;
    use crate::use_cases::fixtures::user;

    #[tokio::test]
    async fn the_language_the_account_chose_comes_first() {
        let alice = user("alice");
        let users = FakeUsers::new(vec![alice.clone()]);
        users
            .set_language(alice.id, Some(Language::Italian))
            .await
            .unwrap();
        users
            .set_last_language(alice.id, Language::German)
            .await
            .unwrap();

        let requested = Some(Language::French);
        assert_eq!(
            language_of_actor(&users, alice.id, requested).await,
            Language::Italian
        );
        assert_eq!(
            language_of_recipient(&users, alice.id, requested).await,
            Language::Italian
        );
    }

    #[tokio::test]
    async fn without_a_choice_the_page_in_use_counts_for_its_reader_and_the_last_one_used_for_a_recipient()
     {
        let alice = user("alice");
        let users = FakeUsers::new(vec![alice.clone()]);
        users
            .set_last_language(alice.id, Language::German)
            .await
            .unwrap();

        let requested = Some(Language::French);
        assert_eq!(
            language_of_actor(&users, alice.id, requested).await,
            Language::French
        );
        assert_eq!(
            language_of_actor(&users, alice.id, None).await,
            Language::German
        );
        assert_eq!(
            language_of_recipient(&users, alice.id, requested).await,
            Language::German
        );
    }

    #[tokio::test]
    async fn a_recipient_nothing_is_known_about_gets_the_administrators_language_else_english() {
        let alice = user("alice");
        let users = FakeUsers::new(vec![alice.clone()]);

        assert_eq!(
            language_of_recipient(&users, alice.id, Some(Language::Spanish)).await,
            Language::Spanish
        );
        assert_eq!(
            language_of_recipient(&users, alice.id, None).await,
            Language::English
        );
        // Neither does an account that is gone hold the mail up.
        assert_eq!(
            language_of_actor(&users, Uuid::new_v4(), None).await,
            Language::English
        );
    }
}
