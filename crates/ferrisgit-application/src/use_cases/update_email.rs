use std::sync::Arc;

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::user::{User, UserRepositoryPort};
use uuid::Uuid;

use crate::account_rules::{ensure_email_available, normalize_email};

pub struct UpdateEmailUseCase {
    users: Arc<dyn UserRepositoryPort>,
}

impl UpdateEmailUseCase {
    pub fn new(users: Arc<dyn UserRepositoryPort>) -> Self {
        Self { users }
    }

    pub async fn execute(&self, user_id: Uuid, email: String) -> Result<User, DomainError> {
        // Writing one's own address differently is always possible, even one no mail reaches (`admin@localhost`).
        let current = self.users.find_by_id(user_id).await?;
        let email = match current {
            Some(user) if user.email.eq_ignore_ascii_case(email.trim()) => email.trim().to_string(),
            _ => normalize_email(&email)?,
        };
        ensure_email_available(&self.users, &email, Some(user_id)).await?;
        self.users.update_email(user_id, email).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeUsers;
    use crate::use_cases::fixtures::user;

    #[tokio::test]
    async fn updates_the_email() {
        let seed = user("florian");
        let use_case = UpdateEmailUseCase::new(Arc::new(FakeUsers::new(vec![seed.clone()])));

        let updated = use_case
            .execute(seed.id, "new@example.com".to_string())
            .await
            .unwrap();

        assert_eq!(updated.email, "new@example.com");
    }

    #[tokio::test]
    async fn refuses_the_email_of_another_account_whatever_its_case() {
        let (seed, other) = (user("florian"), user("alice"));
        let use_case =
            UpdateEmailUseCase::new(Arc::new(FakeUsers::new(vec![seed.clone(), other.clone()])));

        let result = use_case.execute(seed.id, other.email.to_uppercase()).await;

        assert!(
            matches!(&result, Err(DomainError::Conflict(m)) if m == "email already in use"),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn accepts_ones_own_email_written_differently() {
        let seed = user("florian");
        let use_case = UpdateEmailUseCase::new(Arc::new(FakeUsers::new(vec![seed.clone()])));
        let rewritten = seed.email.to_uppercase();

        let updated = use_case.execute(seed.id, rewritten.clone()).await.unwrap();

        assert_eq!(updated.email, rewritten);
    }

    #[tokio::test]
    async fn rejects_an_email_with_no_at_sign() {
        let seed = user("florian");
        let use_case = UpdateEmailUseCase::new(Arc::new(FakeUsers::new(vec![seed.clone()])));

        let result = use_case.execute(seed.id, "not-an-email".to_string()).await;

        assert!(matches!(result, Err(DomainError::Validation(_))));
    }

    #[tokio::test]
    async fn rejects_an_empty_email() {
        let seed = user("florian");
        let use_case = UpdateEmailUseCase::new(Arc::new(FakeUsers::new(vec![seed.clone()])));

        let result = use_case.execute(seed.id, "   ".to_string()).await;

        assert!(matches!(result, Err(DomainError::Validation(_))));
    }
}
