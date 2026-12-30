use std::sync::Arc;

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::issue::{Issue, IssueStatus, IssueStorePort};
use uuid::Uuid;

use super::close_issue::CloseIssueUseCase;
use super::find_issue::find_issue;

pub struct MoveIssueStatusUseCase {
    issues: Arc<dyn IssueStorePort>,
    close_issue: CloseIssueUseCase,
}

impl MoveIssueStatusUseCase {
    pub fn new(issues: Arc<dyn IssueStorePort>, close_issue: CloseIssueUseCase) -> Self {
        Self {
            issues,
            close_issue,
        }
    }

    /// Moving an open issue to `Done` closes it: its author and the webhooks hear about it as with the button.
    pub async fn execute(
        &self,
        issue_id: Uuid,
        status: IssueStatus,
        actor_id: Uuid,
    ) -> Result<Issue, DomainError> {
        let issue = find_issue(self.issues.as_ref(), issue_id).await?;
        if status == IssueStatus::Done && issue.status != IssueStatus::Done {
            return self.close_issue.execute(issue_id, actor_id).await;
        }
        self.issues.update_status(issue_id, status).await?;
        find_issue(self.issues.as_ref(), issue_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        FakeIssues, FakeNotifications, FakeRepositories, FakeUsers, FakeWebhooks,
    };
    use crate::use_cases::fixtures::{issue, repository, user};
    use ferrisgit_domain::notification::NotificationKind;

    struct Fixture {
        use_case: MoveIssueStatusUseCase,
        issue: Issue,
        mover: Uuid,
        notifications: Arc<FakeNotifications>,
        webhooks: Arc<FakeWebhooks>,
    }

    /// An issue in `status`, written by the repository's owner and moved by somebody else.
    fn fixture(status: IssueStatus) -> Fixture {
        let (author, mover) = (user("author"), user("mover"));
        let repo = repository(author.id);
        let issue = Issue {
            status,
            ..issue(repo.id, author.id)
        };
        let mover_id = mover.id;
        let issues = Arc::new(FakeIssues::new(vec![issue.clone()]));
        let notifications = Arc::new(FakeNotifications::empty());
        let webhooks = Arc::new(FakeWebhooks::default());
        let close_issue = CloseIssueUseCase::new(
            issues.clone(),
            Arc::new(FakeRepositories::new(vec![repo])),
            Arc::new(FakeUsers::new(vec![author, mover])),
            notifications.clone(),
            webhooks.clone(),
        );
        Fixture {
            use_case: MoveIssueStatusUseCase::new(issues, close_issue),
            issue,
            mover: mover_id,
            notifications,
            webhooks,
        }
    }

    #[tokio::test]
    async fn moving_an_issue_updates_its_status_and_tells_nobody() {
        let f = fixture(IssueStatus::Todo);

        let moved = f
            .use_case
            .execute(f.issue.id, IssueStatus::InReview, f.mover)
            .await
            .unwrap();

        assert_eq!(moved.status, IssueStatus::InReview);
        assert!(f.notifications.snapshot().is_empty());
        assert!(f.webhooks.dispatched().is_empty());
    }

    #[tokio::test]
    async fn moving_an_issue_to_done_closes_it() {
        let f = fixture(IssueStatus::InReview);

        let moved = f
            .use_case
            .execute(f.issue.id, IssueStatus::Done, f.mover)
            .await
            .unwrap();

        assert_eq!(moved.status, IssueStatus::Done);
        let notified = f.notifications.snapshot();
        assert_eq!(notified.len(), 1);
        assert_eq!(notified[0].kind, NotificationKind::IssueClosed);
        assert_eq!(notified[0].recipient_id, f.issue.author_id);
        assert_eq!(f.webhooks.dispatched().len(), 1);
    }

    #[tokio::test]
    async fn an_issue_already_done_is_not_closed_twice() {
        let f = fixture(IssueStatus::Done);

        let moved = f
            .use_case
            .execute(f.issue.id, IssueStatus::Done, f.mover)
            .await
            .unwrap();

        assert_eq!(moved.status, IssueStatus::Done);
        assert!(f.notifications.snapshot().is_empty());
        assert!(f.webhooks.dispatched().is_empty());
    }

    #[tokio::test]
    async fn moving_an_unknown_issue_is_not_found() {
        let f = fixture(IssueStatus::Todo);

        for status in [IssueStatus::InReview, IssueStatus::Done] {
            let result = f.use_case.execute(Uuid::new_v4(), status, f.mover).await;

            assert!(matches!(result, Err(DomainError::NotFound(_))));
        }
    }
}
