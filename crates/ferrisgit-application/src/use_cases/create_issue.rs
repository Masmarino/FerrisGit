use std::sync::Arc;

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::issue::{Issue, IssueStorePort, NewIssue};
use ferrisgit_domain::issue_type::{IssueFieldValues, IssueTypes};
use ferrisgit_domain::text_limits::{check_text, check_title};
use uuid::Uuid;

use super::set_issue_parent::find_parent;

/// What is entered to open an issue.
#[derive(Default)]
pub struct IssueDraft {
    pub title: String,
    pub description: String,
    /// The default type without it.
    pub kind: Option<String>,
    pub parent_number: Option<i32>,
    pub fields: IssueFieldValues,
}

pub struct CreateIssueUseCase {
    issues: Arc<dyn IssueStorePort>,
}

impl CreateIssueUseCase {
    pub fn new(issues: Arc<dyn IssueStorePort>) -> Self {
        Self { issues }
    }

    /// `types` are those of the repository.
    pub async fn execute(
        &self,
        repository_id: Uuid,
        author_id: Uuid,
        types: &IssueTypes,
        draft: IssueDraft,
    ) -> Result<Issue, DomainError> {
        check_title("a title", &draft.title)?;
        check_text("a description", &draft.description)?;
        let kind = types.offered(draft.kind.as_deref())?;
        let fields = kind.check_values(draft.fields)?;
        let parent_issue_id = find_parent(
            self.issues.as_ref(),
            types,
            repository_id,
            kind.level,
            draft.parent_number,
        )
        .await?;
        self.issues
            .create(NewIssue {
                repository_id,
                author_id,
                title: draft.title,
                description: draft.description,
                kind: kind.key.clone(),
                parent_issue_id,
                fields,
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeIssues;
    use ferrisgit_domain::issue::IssueStatus;

    #[tokio::test]
    async fn creating_an_issue_stores_it_as_open_with_no_assignee() {
        let repository_id = Uuid::new_v4();
        let author_id = Uuid::new_v4();
        let use_case = CreateIssueUseCase::new(Arc::new(FakeIssues::empty()));

        let issue = use_case
            .execute(
                repository_id,
                author_id,
                &IssueTypes::resolve(&[]),
                IssueDraft {
                    title: "Bug in login".to_string(),
                    kind: Some("bug".to_string()),
                    ..IssueDraft::default()
                },
            )
            .await
            .unwrap();

        assert_eq!(issue.repository_id, repository_id);
        assert_eq!(issue.author_id, author_id);
        assert_eq!(issue.title, "Bug in login");
        assert_eq!(issue.status, IssueStatus::Todo);
        assert_eq!(issue.kind, "bug");
        assert_eq!(issue.assignee_id, None);
        assert_eq!(issue.number, 1);
    }
}
