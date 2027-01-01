use std::sync::Arc;

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::group::GroupStorePort;
use ferrisgit_domain::issue::{Issue, IssueChanges, IssueStorePort};
use ferrisgit_domain::issue_type::{IssueFieldValues, IssueLevel, IssueTypeDefinition, IssueTypes};
use ferrisgit_domain::milestone::MilestoneStorePort;
use ferrisgit_domain::repository::RepositoryStorePort;
use ferrisgit_domain::text_limits::{check_text, check_title};
use uuid::Uuid;

use super::require_in_scope::require_milestone_in_scope;
use super::set_issue_parent::find_parent;

/// What replaces the issue's own. `None` leaves the parent or the fields as they are.
pub struct IssueEdit {
    pub title: String,
    pub description: String,
    pub kind: String,
    pub milestone_id: Option<Uuid>,
    pub parent_number: Option<Option<i32>>,
    pub fields: Option<IssueFieldValues>,
}

pub struct UpdateIssueUseCase {
    issues: Arc<dyn IssueStorePort>,
    repositories: Arc<dyn RepositoryStorePort>,
    milestones: Arc<dyn MilestoneStorePort>,
    groups: Arc<dyn GroupStorePort>,
}

impl UpdateIssueUseCase {
    pub fn new(
        issues: Arc<dyn IssueStorePort>,
        repositories: Arc<dyn RepositoryStorePort>,
        milestones: Arc<dyn MilestoneStorePort>,
        groups: Arc<dyn GroupStorePort>,
    ) -> Self {
        Self {
            issues,
            repositories,
            milestones,
            groups,
        }
    }

    /// `types` are those of the issue's repository.
    pub async fn execute(
        &self,
        issue_id: Uuid,
        types: &IssueTypes,
        edit: IssueEdit,
    ) -> Result<Issue, DomainError> {
        check_title("a title", &edit.title)?;
        check_text("a description", &edit.description)?;
        let existing = self
            .issues
            .find_by_id(issue_id)
            .await?
            .ok_or_else(|| DomainError::NotFound("issue".to_string()))?;

        let parent_issue_id = self.check_parent(&existing, types, &edit).await?;
        let fields = check_fields(&existing, types, &edit)?;

        if let Some(milestone_id) = edit.milestone_id {
            let repository = self
                .repositories
                .find_by_id(existing.repository_id)
                .await?
                .ok_or_else(|| DomainError::NotFound("repository".to_string()))?;
            require_milestone_in_scope(
                self.milestones.as_ref(),
                &self.groups,
                &repository,
                milestone_id,
            )
            .await?;
        }

        let changes = IssueChanges {
            title: edit.title,
            description: edit.description,
            kind: edit.kind,
            parent_issue_id,
            fields,
        };
        self.issues.update_fields(issue_id, changes).await?;
        self.issues
            .set_milestone(issue_id, edit.milestone_id)
            .await?;
        self.issues
            .find_by_id(issue_id)
            .await?
            .ok_or_else(|| DomainError::NotFound("issue".to_string()))
    }

    /// The parent after the edit. A type of another level moves the issue in the hierarchy: what is under it would no
    /// longer fit, and its parent has to be chosen again.
    async fn check_parent(
        &self,
        issue: &Issue,
        types: &IssueTypes,
        edit: &IssueEdit,
    ) -> Result<Option<Uuid>, DomainError> {
        let level = new_type(issue, types, &edit.kind)?.level;
        let moves = level != types.of_issue(&issue.kind).level;
        if moves && !self.issues.child_progress(&[issue.id]).await?.is_empty() {
            return Err(DomainError::Validation(
                "this issue has others under it: take them out before giving it this type"
                    .to_string(),
            ));
        }
        let number = match edit.parent_number {
            Some(number) => number,
            None if !moves => return Ok(issue.parent_issue_id),
            None if issue.parent_issue_id.is_some() && level != IssueLevel::Subtask => {
                return Err(DomainError::Validation(
                    "this issue is part of another one: take it out before giving it this type"
                        .to_string(),
                ));
            }
            None => None,
        };
        let parent = find_parent(
            self.issues.as_ref(),
            types,
            issue.repository_id,
            level,
            number,
        )
        .await?;
        if parent == Some(issue.id) {
            return Err(DomainError::Validation(
                "an issue can't be its own parent".to_string(),
            ));
        }
        Ok(parent)
    }
}

/// An issue keeps a type that is no longer offered, but can't take one.
fn new_type(
    issue: &Issue,
    types: &IssueTypes,
    kind: &str,
) -> Result<IssueTypeDefinition, DomainError> {
    if kind == issue.kind {
        Ok(types.of_issue(kind))
    } else {
        types.offered(Some(kind)).cloned()
    }
}

/// The values after the edit. Those of the fields that the type doesn't have are kept: they come back with the former
/// type.
fn check_fields(
    issue: &Issue,
    types: &IssueTypes,
    edit: &IssueEdit,
) -> Result<IssueFieldValues, DomainError> {
    let kind = new_type(issue, types, &edit.kind)?;
    let given = match &edit.fields {
        Some(given) => given.clone(),
        None if edit.kind == issue.kind => return Ok(issue.fields.clone()),
        None => kind.own_values(&issue.fields),
    };
    let checked = kind.check_values(given)?;
    let mut fields = issue.fields.clone();
    for field in &kind.fields {
        fields.remove(&field.key);
    }
    fields.extend(checked);
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeGroups, FakeIssues, FakeMilestones, FakeRepositories};
    use crate::use_cases::fixtures;
    use ferrisgit_domain::group::Group;
    use ferrisgit_domain::milestone::NewMilestone;
    use ferrisgit_domain::repository::Repository;

    fn repository(id: Uuid) -> Repository {
        fixtures::repository_with_id(id, Uuid::new_v4())
    }

    fn issue(id: Uuid, repository_id: Uuid) -> Issue {
        Issue {
            id,
            title: "old title".to_string(),
            description: "old description".to_string(),
            ..fixtures::issue(repository_id, Uuid::new_v4())
        }
    }

    fn edit(title: &str, description: &str, kind: &str, milestone_id: Option<Uuid>) -> IssueEdit {
        IssueEdit {
            title: title.to_string(),
            description: description.to_string(),
            kind: kind.to_string(),
            milestone_id,
            parent_number: None,
            fields: None,
        }
    }

    fn use_case(
        issue_store: Arc<FakeIssues>,
        repository: Repository,
        milestones: Arc<FakeMilestones>,
        group_chain: Vec<Group>,
    ) -> UpdateIssueUseCase {
        let repositories: Arc<dyn RepositoryStorePort> =
            Arc::new(FakeRepositories::new(vec![repository]));
        let groups: Arc<dyn GroupStorePort> = Arc::new(FakeGroups::new(group_chain));
        UpdateIssueUseCase::new(issue_store, repositories, milestones, groups)
    }

    #[tokio::test]
    async fn updating_an_issue_changes_title_description_and_kind() {
        let issue_id = Uuid::new_v4();
        let repository_id = Uuid::new_v4();
        let store = Arc::new(FakeIssues::new(vec![issue(issue_id, repository_id)]));
        let use_case = use_case(
            store,
            repository(repository_id),
            Arc::new(FakeMilestones::empty()),
            vec![],
        );

        let updated = use_case
            .execute(
                issue_id,
                &IssueTypes::resolve(&[]),
                edit("new title", "new description", "feature", None),
            )
            .await
            .unwrap();

        assert_eq!(updated.title, "new title");
        assert_eq!(updated.description, "new description");
        assert_eq!(updated.kind, "feature");
    }

    #[tokio::test]
    async fn assigning_a_milestone_in_scope_sets_it_on_the_issue() {
        let issue_id = Uuid::new_v4();
        let repository_id = Uuid::new_v4();
        let store = Arc::new(FakeIssues::new(vec![issue(issue_id, repository_id)]));
        let milestones = Arc::new(FakeMilestones::empty());
        let milestone = milestones
            .create(NewMilestone {
                title: "v1".to_string(),
                description: String::new(),
                due_date: None,
                repository_id: Some(repository_id),
                group_id: None,
            })
            .await
            .unwrap();
        let use_case = use_case(store, repository(repository_id), milestones, vec![]);

        let updated = use_case
            .execute(
                issue_id,
                &IssueTypes::resolve(&[]),
                edit("t", "d", "bug", Some(milestone.id)),
            )
            .await
            .unwrap();

        assert_eq!(updated.milestone_id, Some(milestone.id));
    }

    #[tokio::test]
    async fn assigning_a_milestone_scoped_to_a_different_repository_is_a_validation_error() {
        let issue_id = Uuid::new_v4();
        let repository_id = Uuid::new_v4();
        let other_repository_id = Uuid::new_v4();
        let store = Arc::new(FakeIssues::new(vec![issue(issue_id, repository_id)]));
        let milestones = Arc::new(FakeMilestones::empty());
        let milestone = milestones
            .create(NewMilestone {
                title: "v1".to_string(),
                description: String::new(),
                due_date: None,
                repository_id: Some(other_repository_id),
                group_id: None,
            })
            .await
            .unwrap();
        let use_case = use_case(store, repository(repository_id), milestones, vec![]);

        let result = use_case
            .execute(
                issue_id,
                &IssueTypes::resolve(&[]),
                edit("t", "d", "bug", Some(milestone.id)),
            )
            .await;

        assert!(matches!(result, Err(DomainError::Validation(_))));
    }

    #[tokio::test]
    async fn assigning_an_unknown_milestone_id_is_a_not_found_error() {
        let issue_id = Uuid::new_v4();
        let repository_id = Uuid::new_v4();
        let store = Arc::new(FakeIssues::new(vec![issue(issue_id, repository_id)]));
        let use_case = use_case(
            store,
            repository(repository_id),
            Arc::new(FakeMilestones::empty()),
            vec![],
        );

        let result = use_case
            .execute(
                issue_id,
                &IssueTypes::resolve(&[]),
                edit("t", "d", "bug", Some(Uuid::new_v4())),
            )
            .await;

        assert!(matches!(result, Err(DomainError::NotFound(_))));
    }

    #[tokio::test]
    async fn passing_none_clears_a_previously_set_milestone() {
        let issue_id = Uuid::new_v4();
        let repository_id = Uuid::new_v4();
        let mut seed = issue(issue_id, repository_id);
        seed.milestone_id = Some(Uuid::new_v4());
        let store = Arc::new(FakeIssues::new(vec![seed]));
        let use_case = use_case(
            store,
            repository(repository_id),
            Arc::new(FakeMilestones::empty()),
            vec![],
        );

        let updated = use_case
            .execute(
                issue_id,
                &IssueTypes::resolve(&[]),
                edit("t", "d", "bug", None),
            )
            .await
            .unwrap();

        assert_eq!(updated.milestone_id, None);
    }
}
