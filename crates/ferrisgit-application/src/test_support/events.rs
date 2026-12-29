use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::Utc;
use ferrisgit_domain::audit::{EventPublisherPort, SecurityEvent};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::notification::{NewNotification, Notification, NotificationStorePort};
use ferrisgit_domain::pipeline_events::{JobEvent, PipelineEvent, PipelineEventPublisherPort};
use ferrisgit_domain::webhook::{
    NewWebhook, NewWebhookDelivery, Webhook, WebhookDelivery, WebhookStorePort, WebhookUpdate,
};
use ferrisgit_domain::webhook_dispatcher::WebhookDispatcherPort;
use ferrisgit_domain::webhook_event::WebhookEvent;
use uuid::Uuid;

use super::{filter_in, find_in, row_limit, update_in};

pub struct FakeNotifications {
    notifications: Mutex<Vec<Notification>>,
}

impl FakeNotifications {
    pub fn new(notifications: Vec<Notification>) -> Self {
        Self {
            notifications: Mutex::new(notifications),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn snapshot(&self) -> Vec<Notification> {
        self.notifications.lock().unwrap().clone()
    }
}

#[async_trait]
impl NotificationStorePort for FakeNotifications {
    async fn create(&self, notification: NewNotification) -> Result<(), DomainError> {
        let notification = Notification {
            id: Uuid::new_v4(),
            recipient_id: notification.recipient_id,
            kind: notification.kind,
            repository_owner: notification.repository_owner,
            repository_name: notification.repository_name,
            actor_username: notification.actor_username,
            merge_request_id: notification.merge_request_id,
            merge_request_title: notification.merge_request_title,
            pipeline_id: notification.pipeline_id,
            commit_sha: notification.commit_sha,
            issue_id: notification.issue_id,
            issue_number: notification.issue_number,
            issue_title: notification.issue_title,
            role: notification.role,
            read_at: None,
            created_at: Utc::now(),
        };
        self.notifications.lock().unwrap().push(notification);
        Ok(())
    }

    async fn list_for_recipient(
        &self,
        recipient_id: Uuid,
        limit: i64,
    ) -> Result<Vec<Notification>, DomainError> {
        let mut notifications: Vec<Notification> =
            filter_in(&self.notifications, |n| n.recipient_id == recipient_id);
        notifications.sort_by_key(|n| Reverse(n.created_at));
        notifications.truncate(row_limit(limit));
        Ok(notifications)
    }

    async fn unread_count(&self, recipient_id: Uuid) -> Result<i64, DomainError> {
        Ok(self
            .notifications
            .lock()
            .unwrap()
            .iter()
            .filter(|n| n.recipient_id == recipient_id && n.read_at.is_none())
            .count() as i64)
    }

    /// Succeeds even when nothing matches: wrong recipient, unknown id or already read.
    async fn mark_read(
        &self,
        notification_id: Uuid,
        recipient_id: Uuid,
    ) -> Result<(), DomainError> {
        update_in(
            &self.notifications,
            |n| n.id == notification_id && n.recipient_id == recipient_id && n.read_at.is_none(),
            |n| n.read_at = Some(Utc::now()),
        );
        Ok(())
    }

    async fn mark_all_read(&self, recipient_id: Uuid) -> Result<(), DomainError> {
        for n in self
            .notifications
            .lock()
            .unwrap()
            .iter_mut()
            .filter(|n| n.recipient_id == recipient_id && n.read_at.is_none())
        {
            n.read_at = Some(Utc::now());
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct FakeWebhooks {
    dispatched: Mutex<Vec<(Uuid, WebhookEvent)>>,
}

impl FakeWebhooks {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn dispatched(&self) -> Vec<(Uuid, WebhookEvent)> {
        self.dispatched.lock().unwrap().clone()
    }
}

#[async_trait]
impl WebhookDispatcherPort for FakeWebhooks {
    async fn dispatch(&self, repository_id: Uuid, event: WebhookEvent) -> Result<(), DomainError> {
        self.dispatched.lock().unwrap().push((repository_id, event));
        Ok(())
    }
}

/// Keeps webhook secrets in plaintext, only to show the right secret was passed through.
pub struct FakeWebhookStore {
    webhooks: Mutex<Vec<Webhook>>,
    secrets: Mutex<HashMap<Uuid, String>>,
    deliveries: Mutex<Vec<WebhookDelivery>>,
}

impl FakeWebhookStore {
    pub fn new(webhooks: Vec<Webhook>) -> Self {
        Self {
            webhooks: Mutex::new(webhooks),
            secrets: Mutex::new(HashMap::new()),
            deliveries: Mutex::new(vec![]),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn get(&self, id: Uuid) -> Option<Webhook> {
        find_in(&self.webhooks, |w| w.id == id)
    }

    pub fn snapshot(&self) -> Vec<Webhook> {
        self.webhooks.lock().unwrap().clone()
    }
}

impl Default for FakeWebhookStore {
    fn default() -> Self {
        Self::empty()
    }
}

#[async_trait]
impl WebhookStorePort for FakeWebhookStore {
    async fn create(&self, new_webhook: NewWebhook) -> Result<Webhook, DomainError> {
        let webhook = Webhook {
            id: Uuid::new_v4(),
            repository_id: new_webhook.repository_id,
            url: new_webhook.url,
            events: new_webhook.events,
            active: true,
            created_at: Utc::now(),
        };
        self.secrets
            .lock()
            .unwrap()
            .insert(webhook.id, new_webhook.secret_plaintext);
        self.webhooks.lock().unwrap().push(webhook.clone());
        Ok(webhook)
    }

    async fn list_for_repository(&self, repository_id: Uuid) -> Result<Vec<Webhook>, DomainError> {
        Ok(filter_in(&self.webhooks, |w| {
            w.repository_id == repository_id
        }))
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Webhook>, DomainError> {
        Ok(find_in(&self.webhooks, |w| w.id == id))
    }

    async fn update(
        &self,
        id: Uuid,
        repository_id: Uuid,
        update: WebhookUpdate,
    ) -> Result<Webhook, DomainError> {
        let mut webhooks = self.webhooks.lock().unwrap();
        let webhook = webhooks
            .iter_mut()
            .find(|w| w.id == id && w.repository_id == repository_id)
            .ok_or_else(|| DomainError::NotFound("webhook".to_string()))?;
        if let Some(url) = update.url {
            webhook.url = url;
        }
        if let Some(secret_plaintext) = update.secret_plaintext {
            self.secrets.lock().unwrap().insert(id, secret_plaintext);
        }
        if let Some(events) = update.events {
            webhook.events = events;
        }
        if let Some(active) = update.active {
            webhook.active = active;
        }
        Ok(webhook.clone())
    }

    async fn delete(&self, id: Uuid, repository_id: Uuid) -> Result<(), DomainError> {
        self.webhooks
            .lock()
            .unwrap()
            .retain(|w| !(w.id == id && w.repository_id == repository_id));
        self.secrets.lock().unwrap().remove(&id);
        Ok(())
    }

    async fn list_active_for_event(
        &self,
        repository_id: Uuid,
        event_kind: &str,
    ) -> Result<Vec<Webhook>, DomainError> {
        Ok(filter_in(&self.webhooks, |w| {
            w.repository_id == repository_id && w.active && w.events.iter().any(|e| e == event_kind)
        }))
    }

    async fn resolve_secret_plaintext(&self, webhook_id: Uuid) -> Result<String, DomainError> {
        self.secrets
            .lock()
            .unwrap()
            .get(&webhook_id)
            .cloned()
            .ok_or_else(|| DomainError::NotFound("webhook".to_string()))
    }

    async fn record_delivery(&self, delivery: NewWebhookDelivery) -> Result<(), DomainError> {
        self.deliveries.lock().unwrap().push(WebhookDelivery {
            id: Uuid::new_v4(),
            webhook_id: delivery.webhook_id,
            event_kind: delivery.event_kind,
            http_status: delivery.http_status,
            success: delivery.success,
            error_message: delivery.error_message,
            created_at: Utc::now(),
        });
        Ok(())
    }

    async fn list_deliveries(
        &self,
        webhook_id: Uuid,
        repository_id: Uuid,
        limit: i64,
    ) -> Result<Vec<WebhookDelivery>, DomainError> {
        if !self
            .webhooks
            .lock()
            .unwrap()
            .iter()
            .any(|w| w.id == webhook_id && w.repository_id == repository_id)
        {
            return Err(DomainError::NotFound("webhook".to_string()));
        }
        let mut deliveries: Vec<WebhookDelivery> =
            filter_in(&self.deliveries, |d| d.webhook_id == webhook_id);
        deliveries.sort_by_key(|d| Reverse(d.created_at));
        deliveries.truncate(row_limit(limit));
        Ok(deliveries)
    }
}

#[derive(Default)]
pub struct FakeEvents {
    security: Mutex<Vec<(SecurityEvent, Option<Uuid>)>>,
    pipeline: Mutex<Vec<(Uuid, PipelineEvent)>>,
    job: Mutex<Vec<(Uuid, JobEvent)>>,
}

impl FakeEvents {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn security_events(&self) -> Vec<(SecurityEvent, Option<Uuid>)> {
        self.security.lock().unwrap().clone()
    }

    pub fn pipeline_events(&self) -> Vec<(Uuid, PipelineEvent)> {
        self.pipeline.lock().unwrap().clone()
    }

    pub fn job_events(&self) -> Vec<(Uuid, JobEvent)> {
        self.job.lock().unwrap().clone()
    }
}

#[async_trait]
impl EventPublisherPort for FakeEvents {
    async fn publish_security_event(
        &self,
        event: SecurityEvent,
        actor_id: Option<Uuid>,
    ) -> Result<(), DomainError> {
        self.security.lock().unwrap().push((event, actor_id));
        Ok(())
    }
}

#[async_trait]
impl PipelineEventPublisherPort for FakeEvents {
    async fn publish_pipeline_event(
        &self,
        pipeline_id: Uuid,
        event: PipelineEvent,
    ) -> Result<(), DomainError> {
        self.pipeline.lock().unwrap().push((pipeline_id, event));
        Ok(())
    }

    async fn publish_job_event(&self, job_id: Uuid, event: JobEvent) -> Result<(), DomainError> {
        self.job.lock().unwrap().push((job_id, event));
        Ok(())
    }
}
