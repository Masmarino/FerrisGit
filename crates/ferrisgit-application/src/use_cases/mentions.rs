use std::sync::Arc;

use ferrisgit_domain::issue::Issue;
use ferrisgit_domain::merge_request::MergeRequest;
use ferrisgit_domain::notification::{NewNotification, NotificationKind, NotificationStorePort};
use ferrisgit_domain::repository::RepositoryStorePort;
use ferrisgit_domain::text_references::mentions;
use ferrisgit_domain::user::UserRepositoryPort;
use uuid::Uuid;

use super::event_context::EventContext;

/// Where someone is mentioned: in its description or in one of its comments.
#[derive(Clone, Copy)]
pub enum MentionedIn<'a> {
    Issue(&'a Issue),
    MergeRequest(&'a MergeRequest),
}

impl MentionedIn<'_> {
    fn repository_id(self) -> Uuid {
        match self {
            Self::Issue(issue) => issue.repository_id,
            Self::MergeRequest(mr) => mr.repository_id,
        }
    }

    fn notification(self, ctx: &EventContext, recipient_id: Uuid) -> NewNotification {
        match self {
            Self::Issue(issue) => NewNotification {
                issue_id: Some(issue.id),
                issue_number: Some(issue.number),
                issue_title: Some(issue.title.clone()),
                ..ctx.notification(NotificationKind::IssueMentioned, recipient_id)
            },
            Self::MergeRequest(mr) => NewNotification {
                merge_request_id: Some(mr.id),
                merge_request_title: Some(mr.title.clone()),
                ..ctx.notification(NotificationKind::MergeRequestMentioned, recipient_id)
            },
        }
    }
}

/// Notifies the people `text` mentions, the actor aside, and says who they are. Best effort: a name nobody has is plain
/// text, and the store drops the notifications of those who can't read the repository.
pub(crate) async fn notify_mentioned(
    users: &dyn UserRepositoryPort,
    notifications: &dyn NotificationStorePort,
    ctx: &EventContext,
    actor_id: Uuid,
    place: MentionedIn<'_>,
    names: &[String],
) -> Vec<Uuid> {
    let mut notified = Vec::new();
    for name in names {
        let Ok(Some(user)) = users.find_by_username_ignore_case(name).await else {
            continue;
        };
        if user.id == actor_id {
            continue;
        }
        notifications
            .create(place.notification(ctx, user.id))
            .await
            .ok();
        notified.push(user.id);
    }
    notified
}

/// For a description that was just written or edited.
pub struct NotifyMentionsUseCase {
    repositories: Arc<dyn RepositoryStorePort>,
    users: Arc<dyn UserRepositoryPort>,
    notifications: Arc<dyn NotificationStorePort>,
}

impl NotifyMentionsUseCase {
    pub fn new(
        repositories: Arc<dyn RepositoryStorePort>,
        users: Arc<dyn UserRepositoryPort>,
        notifications: Arc<dyn NotificationStorePort>,
    ) -> Self {
        Self {
            repositories,
            users,
            notifications,
        }
    }

    /// `before` is the text it replaces: those it already mentioned were told then.
    pub async fn execute(&self, actor_id: Uuid, place: MentionedIn<'_>, text: &str, before: &str) {
        let known = mentions(before);
        let names: Vec<String> = mentions(text)
            .into_iter()
            .filter(|name| !known.contains(name))
            .collect();
        if names.is_empty() {
            return;
        }
        let (repositories, users) = (self.repositories.as_ref(), self.users.as_ref());
        let repository_id = place.repository_id();
        let Some(ctx) = EventContext::load(repositories, users, repository_id, actor_id).await
        else {
            return;
        };
        let notifications = self.notifications.as_ref();
        notify_mentioned(users, notifications, &ctx, actor_id, place, &names).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeNotifications, FakeRepositories, FakeUsers};
    use crate::use_cases::fixtures::{merge_request, repository, user};

    #[tokio::test]
    async fn an_edit_only_tells_those_it_adds() {
        let [owner, ana, bob] = ["owner", "Ana", "bob"].map(user);
        let repo = repository(owner.id);
        let mr = merge_request(repo.id, owner.id);
        let notifications = Arc::new(FakeNotifications::empty());
        let use_case = NotifyMentionsUseCase::new(
            Arc::new(FakeRepositories::new(vec![repo])),
            Arc::new(FakeUsers::new(vec![
                owner.clone(),
                ana.clone(),
                bob.clone(),
            ])),
            notifications.clone(),
        );
        let place = MentionedIn::MergeRequest(&mr);

        use_case
            .execute(owner.id, place, "@ana @bob @owner @nobody", "hello @bob")
            .await;

        let sent = notifications.snapshot();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].recipient_id, ana.id);
        assert_eq!(sent[0].kind, NotificationKind::MergeRequestMentioned);
        assert_eq!(sent[0].merge_request_id, Some(mr.id));
    }
}
