use std::sync::Arc;

use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::notification::{
    NewNotification, Notification, NotificationKind, NotificationStorePort,
};
use ferrisgit_domain::repository::{RepositoryStorePort, RepositoryVisibility};
use uuid::Uuid;

use crate::use_cases::protected_branches::ProtectedBranches;

/// Drops the notifications of people who can't read the repository any more: the author of an issue or of a merge request
/// stays its author after losing access, and a notification carries titles.
pub struct ReadersOnlyNotifications {
    store: Arc<dyn NotificationStorePort>,
    repositories: Arc<dyn RepositoryStorePort>,
    access: Arc<ProtectedBranches>,
}

impl ReadersOnlyNotifications {
    pub fn new(
        store: Arc<dyn NotificationStorePort>,
        repositories: Arc<dyn RepositoryStorePort>,
        access: Arc<ProtectedBranches>,
    ) -> Self {
        Self {
            store,
            repositories,
            access,
        }
    }

    async fn can_read(&self, notification: &NewNotification) -> Result<bool, DomainError> {
        // Tells someone they have just lost access.
        if notification.kind == NotificationKind::CollaboratorRemoved {
            return Ok(true);
        }
        let Some(repo) = self
            .repositories
            .find_by_id(notification.repository_id)
            .await?
        else {
            return Ok(false);
        };
        Ok(repo.visibility == RepositoryVisibility::Public
            || self
                .access
                .role(&repo, notification.recipient_id)
                .await?
                .is_some())
    }
}

#[async_trait]
impl NotificationStorePort for ReadersOnlyNotifications {
    async fn create(&self, notification: NewNotification) -> Result<(), DomainError> {
        if !self.can_read(&notification).await? {
            return Ok(());
        }
        self.store.create(notification).await
    }

    async fn list_for_recipient(
        &self,
        recipient_id: Uuid,
        limit: i64,
    ) -> Result<Vec<Notification>, DomainError> {
        self.store.list_for_recipient(recipient_id, limit).await
    }

    async fn unread_count(&self, recipient_id: Uuid) -> Result<i64, DomainError> {
        self.store.unread_count(recipient_id).await
    }

    async fn mark_read(
        &self,
        notification_id: Uuid,
        recipient_id: Uuid,
    ) -> Result<(), DomainError> {
        self.store.mark_read(notification_id, recipient_id).await
    }

    async fn mark_all_read(&self, recipient_id: Uuid) -> Result<(), DomainError> {
        self.store.mark_all_read(recipient_id).await
    }
}
