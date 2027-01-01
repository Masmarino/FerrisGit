use std::sync::Arc;

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::issue::{Issue, IssueStorePort};
use ferrisgit_domain::issue_type::{IssueLevel, IssueTypes};
use uuid::Uuid;

/// The id of the parent an issue of this level may have: an issue of its repository, exactly one level above.
pub(crate) async fn find_parent(
    issues: &dyn IssueStorePort,
    types: &IssueTypes,
    repository_id: Uuid,
    level: IssueLevel,
    number: Option<i32>,
) -> Result<Option<Uuid>, DomainError> {
    let Some(number) = number else {
        if level == IssueLevel::Subtask {
            return Err(DomainError::Validation(
                "a sub-task needs a parent issue".to_string(),
            ));
        }
        return Ok(None);
    };
    let Some(level_of_parent) = level.of_parent() else {
        return Err(DomainError::Validation(
            "an epic can't be part of another issue".to_string(),
        ));
    };
    let parent = issues
        .find_by_number(repository_id, number)
        .await?
        .ok_or_else(|| DomainError::NotFound("parent issue".to_string()))?;
    if types.of_issue(&parent.kind).level != level_of_parent {
        return Err(DomainError::Validation(match level_of_parent {
            IssueLevel::Epic => format!("#{number} is not an epic"),
            _ => format!("#{number} can't have sub-tasks: it is an epic or a sub-task itself"),
        }));
    }
    Ok(Some(parent.id))
}

/// Puts an issue under another one of its repository, or takes it out.
pub struct SetIssueParentUseCase {
    issues: Arc<dyn IssueStorePort>,
}

impl SetIssueParentUseCase {
    pub fn new(issues: Arc<dyn IssueStorePort>) -> Self {
        Self { issues }
    }

    /// `types` are those of the issue's repository.
    pub async fn execute(
        &self,
        issue: Issue,
        types: &IssueTypes,
        parent_number: Option<i32>,
    ) -> Result<Issue, DomainError> {
        let parent_issue_id = find_parent(
            self.issues.as_ref(),
            types,
            issue.repository_id,
            types.of_issue(&issue.kind).level,
            parent_number,
        )
        .await?;
        self.issues.set_parent(issue.id, parent_issue_id).await?;
        Ok(Issue {
            parent_issue_id,
            ..issue
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeGroups, FakeIssues, FakeMilestones, FakeRepositories};
    use crate::use_cases::create_issue::{CreateIssueUseCase, IssueDraft};
    use crate::use_cases::update_issue::{IssueEdit, UpdateIssueUseCase};
    use ferrisgit_domain::issue_type::{
        IssueField, IssueFieldKind, IssueFieldValues, IssueTypeDefinition, IssueTypeLayer,
        IssueTypeScheme, IssueTypeScope,
    };
    use serde_json::json;

    struct Setup {
        issues: Arc<FakeIssues>,
        repository_id: Uuid,
        types: IssueTypes,
    }

    impl Setup {
        /// On top of the built-in types, `incident` has a required severity, and features are no longer offered.
        fn new() -> Self {
            let repository_id = Uuid::new_v4();
            let incident = IssueTypeDefinition {
                key: "incident".to_string(),
                name: "Incident".to_string(),
                description: String::new(),
                icon: "flag".to_string(),
                color: "#112233".to_string(),
                level: IssueLevel::Standard,
                template: String::new(),
                fields: vec![IssueField {
                    key: "severity".to_string(),
                    name: "Severity".to_string(),
                    kind: IssueFieldKind::Text,
                    required: true,
                    options: Vec::new(),
                }],
            };
            Self {
                issues: Arc::new(FakeIssues::empty()),
                repository_id,
                types: IssueTypes::resolve(&[IssueTypeLayer {
                    scope: IssueTypeScope::Repository(repository_id),
                    types: vec![incident],
                    scheme: Some(IssueTypeScheme {
                        disabled: vec!["feature".to_string()],
                        ..IssueTypeScheme::default()
                    }),
                }]),
            }
        }

        async fn create(&self, kind: &str, parent: Option<i32>) -> Result<Issue, DomainError> {
            self.create_with(kind, parent, IssueFieldValues::new())
                .await
        }

        async fn create_with(
            &self,
            kind: &str,
            parent_number: Option<i32>,
            fields: IssueFieldValues,
        ) -> Result<Issue, DomainError> {
            CreateIssueUseCase::new(self.issues.clone())
                .execute(
                    self.repository_id,
                    Uuid::new_v4(),
                    &self.types,
                    IssueDraft {
                        title: "title".to_string(),
                        kind: Some(kind.to_string()),
                        parent_number,
                        fields,
                        ..IssueDraft::default()
                    },
                )
                .await
        }

        async fn set_parent(
            &self,
            issue: &Issue,
            parent: Option<i32>,
        ) -> Result<Issue, DomainError> {
            SetIssueParentUseCase::new(self.issues.clone())
                .execute(issue.clone(), &self.types, parent)
                .await
        }

        async fn convert(
            &self,
            issue: &Issue,
            kind: &str,
            parent_number: Option<Option<i32>>,
            fields: Option<IssueFieldValues>,
        ) -> Result<Issue, DomainError> {
            UpdateIssueUseCase::new(
                self.issues.clone(),
                Arc::new(FakeRepositories::empty()),
                Arc::new(FakeMilestones::empty()),
                Arc::new(FakeGroups::empty()),
            )
            .execute(
                issue.id,
                &self.types,
                IssueEdit {
                    title: "title".to_string(),
                    description: String::new(),
                    kind: kind.to_string(),
                    milestone_id: None,
                    parent_number,
                    fields,
                },
            )
            .await
        }
    }

    fn severity(value: &str) -> IssueFieldValues {
        IssueFieldValues::from_iter([("severity".to_string(), json!(value))])
    }

    fn refusal(result: Result<Issue, DomainError>) -> String {
        match result {
            Err(DomainError::Validation(message)) => message,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn an_issue_goes_under_the_level_above_it_and_can_leave() {
        let setup = Setup::new();
        let epic = setup.create("epic", None).await.unwrap();
        let bug = setup.create("bug", Some(1)).await.unwrap();
        assert_eq!(bug.parent_issue_id, Some(epic.id));
        let subtask = setup.create("subtask", Some(2)).await.unwrap();
        assert_eq!(subtask.parent_issue_id, Some(bug.id));

        let out = setup.set_parent(&bug, None).await.unwrap();
        assert_eq!(out.parent_issue_id, None);
        assert_eq!(
            setup.issues.get(bug.id).unwrap().parent_issue_id,
            None,
            "stored too"
        );
        assert!(
            refusal(setup.set_parent(&subtask, None).await).contains("needs a parent"),
            "a sub-task never stands alone"
        );
    }

    #[tokio::test]
    async fn any_other_parent_is_refused() {
        let setup = Setup::new();
        setup.create("epic", None).await.unwrap();
        let bug = setup.create("bug", None).await.unwrap();
        let task = setup.create("task", None).await.unwrap();

        assert_eq!(
            refusal(setup.set_parent(&task, Some(bug.number)).await),
            "#2 is not an epic"
        );
        assert!(refusal(setup.create("subtask", Some(1)).await).contains("can't have sub-tasks"));
        assert!(refusal(setup.create("epic", Some(1)).await).contains("an epic can't"));
        assert!(refusal(setup.create("subtask", None).await).contains("needs a parent"));
        assert!(matches!(
            setup.set_parent(&task, Some(99)).await,
            Err(DomainError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn a_type_of_another_level_needs_the_issue_to_fit_there() {
        let setup = Setup::new();
        let epic = setup.create("epic", None).await.unwrap();
        let task = setup.create("task", Some(1)).await.unwrap();
        let alone = setup.create("task", None).await.unwrap();

        assert!(refusal(setup.convert(&epic, "task", None, None).await).contains("under it"));
        assert!(refusal(setup.convert(&task, "epic", None, None).await).contains("take it out"));
        assert!(
            refusal(setup.convert(&alone, "subtask", None, None).await).contains("needs a parent")
        );
        assert!(
            refusal(
                setup
                    .convert(&alone, "subtask", Some(Some(alone.number)), None)
                    .await
            )
            .contains("its own parent")
        );

        let subtask = setup
            .convert(&alone, "subtask", Some(Some(task.number)), None)
            .await
            .unwrap();
        assert_eq!(subtask.parent_issue_id, Some(task.id));
        let back = setup
            .convert(&subtask, "bug", Some(None), None)
            .await
            .unwrap();
        assert_eq!(back.parent_issue_id, None);
        let kept = setup.convert(&task, "bug", None, None).await.unwrap();
        assert_eq!(kept.parent_issue_id, Some(epic.id), "same level");
    }

    #[tokio::test]
    async fn a_type_that_is_no_longer_offered_stays_on_its_issues_only() {
        let setup = Setup::new();
        assert!(refusal(setup.create("feature", None).await).contains("no longer offered"));
        assert!(refusal(setup.create("story", None).await).contains("unknown"));

        let old = Issue {
            kind: "feature".to_string(),
            ..crate::use_cases::fixtures::issue(setup.repository_id, Uuid::new_v4())
        };
        let setup = Setup {
            issues: Arc::new(FakeIssues::new(vec![old.clone()])),
            ..setup
        };
        assert!(setup.convert(&old, "feature", None, None).await.is_ok());
    }

    #[tokio::test]
    async fn the_fields_follow_the_type() {
        let setup = Setup::new();
        assert!(refusal(setup.create("incident", None).await).contains("required"));
        let incident = setup
            .create_with("incident", None, severity("High"))
            .await
            .unwrap();
        assert_eq!(incident.fields, severity("High"));

        let same = setup
            .convert(&incident, "incident", None, None)
            .await
            .unwrap();
        assert_eq!(same.fields, severity("High"), "left out, they stay");
        assert!(
            refusal(
                setup
                    .convert(&incident, "incident", None, Some(severity("")))
                    .await
            )
            .contains("required")
        );

        let task = setup.convert(&incident, "task", None, None).await.unwrap();
        let again = setup.convert(&task, "incident", None, None).await.unwrap();
        assert_eq!(again.fields, severity("High"), "they come back");

        let plain = setup.create("task", None).await.unwrap();
        assert!(refusal(setup.convert(&plain, "incident", None, None).await).contains("required"));
    }
}
