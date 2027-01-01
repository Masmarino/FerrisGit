use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::issue::{
    ChildProgress, Issue, IssueChanges, IssueComment, IssueFilter, IssueReference, IssueStatus,
    IssueStorePort, NewIssue, NewIssueComment,
};
use ferrisgit_domain::issue_comment::IssueCommentPort;
use ferrisgit_domain::label::{Label, LabelStorePort, NewLabel};
use ferrisgit_domain::milestone::{Milestone, MilestoneState, MilestoneStorePort, NewMilestone};
use uuid::Uuid;

use super::{filter_in, find_in, row_limit, update_in};

pub struct FakeIssues {
    issues: Mutex<Vec<Issue>>,
    comments: Mutex<Vec<IssueComment>>,
    list_assigned_to_calls: Mutex<Vec<(Uuid, Vec<Uuid>)>>,
}

impl FakeIssues {
    pub fn new(issues: Vec<Issue>) -> Self {
        Self {
            issues: Mutex::new(issues),
            comments: Mutex::new(vec![]),
            list_assigned_to_calls: Mutex::new(vec![]),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn get(&self, id: Uuid) -> Option<Issue> {
        find_in(&self.issues, |i| i.id == id)
    }

    pub fn snapshot(&self) -> Vec<Issue> {
        self.issues.lock().unwrap().clone()
    }

    /// Records calls, because correct filtering here would return the same rows for a wrongly scoped call.
    pub fn list_assigned_to_calls(&self) -> Vec<(Uuid, Vec<Uuid>)> {
        self.list_assigned_to_calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl IssueStorePort for FakeIssues {
    async fn create(&self, new_issue: NewIssue) -> Result<Issue, DomainError> {
        let mut issues = self.issues.lock().unwrap();
        let number = issues
            .iter()
            .filter(|i| i.repository_id == new_issue.repository_id)
            .count() as i32
            + 1;
        let issue = Issue {
            id: Uuid::new_v4(),
            repository_id: new_issue.repository_id,
            number,
            author_id: new_issue.author_id,
            assignee_id: None,
            milestone_id: None,
            title: new_issue.title,
            description: new_issue.description,
            status: IssueStatus::Todo,
            kind: new_issue.kind,
            parent_issue_id: new_issue.parent_issue_id,
            fields: new_issue.fields,
            created_at: Utc::now(),
            closed_at: None,
        };
        issues.push(issue.clone());
        Ok(issue)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Issue>, DomainError> {
        Ok(find_in(&self.issues, |i| i.id == id))
    }

    async fn find_by_number(
        &self,
        repository_id: Uuid,
        number: i32,
    ) -> Result<Option<Issue>, DomainError> {
        Ok(find_in(&self.issues, |i| {
            i.repository_id == repository_id && i.number == number
        }))
    }

    async fn list_for_repository(&self, repository_id: Uuid) -> Result<Vec<Issue>, DomainError> {
        let mut issues: Vec<Issue> = filter_in(&self.issues, |i| i.repository_id == repository_id);
        issues.sort_by_key(|i| i.number);
        Ok(issues)
    }

    /// There's no issue-label association here, so a non-empty `label_ids` narrows to nothing.
    async fn list_for_repository_filtered(
        &self,
        repository_id: Uuid,
        filter: IssueFilter,
        _page: ferrisgit_domain::text_limits::Page,
    ) -> Result<Vec<Issue>, DomainError> {
        if filter.label_ids.is_some_and(|ids| !ids.is_empty()) {
            return Ok(vec![]);
        }
        let mut issues: Vec<Issue> = filter_in(&self.issues, |i| {
            i.repository_id == repository_id
                && filter
                    .milestone_id
                    .is_none_or(|m| i.milestone_id == Some(m))
                && filter.kind.as_ref().is_none_or(|kind| i.kind == *kind)
                && filter
                    .parent_issue_id
                    .is_none_or(|parent| i.parent_issue_id == Some(parent))
        });
        issues.sort_by_key(|i| i.number);
        Ok(issues)
    }

    async fn references(&self, ids: &[Uuid]) -> Result<Vec<IssueReference>, DomainError> {
        Ok(filter_in(&self.issues, |i| ids.contains(&i.id))
            .into_iter()
            .map(|issue| IssueReference {
                id: issue.id,
                number: issue.number,
                title: issue.title,
            })
            .collect())
    }

    async fn child_progress(
        &self,
        ids: &[Uuid],
    ) -> Result<HashMap<Uuid, ChildProgress>, DomainError> {
        let mut progress: HashMap<Uuid, ChildProgress> = HashMap::new();
        for issue in self.snapshot() {
            if let Some(parent) = issue.parent_issue_id.filter(|id| ids.contains(id)) {
                let counts = progress.entry(parent).or_default();
                counts.total += 1;
                counts.closed += i64::from(issue.status == IssueStatus::Done);
            }
        }
        Ok(progress)
    }

    async fn set_parent(&self, id: Uuid, parent_issue_id: Option<Uuid>) -> Result<(), DomainError> {
        update_in(
            &self.issues,
            |i| i.id == id,
            |issue| issue.parent_issue_id = parent_issue_id,
        );
        Ok(())
    }

    /// Silent no-op for an unknown `id`, like an `UPDATE` matching zero rows.
    async fn update_fields(&self, id: Uuid, changes: IssueChanges) -> Result<(), DomainError> {
        update_in(
            &self.issues,
            |i| i.id == id,
            |issue| {
                issue.title = changes.title;
                issue.description = changes.description;
                issue.kind = changes.kind;
                issue.parent_issue_id = changes.parent_issue_id;
                issue.fields = changes.fields;
            },
        );
        Ok(())
    }

    async fn update_status(&self, id: Uuid, status: IssueStatus) -> Result<(), DomainError> {
        update_in(
            &self.issues,
            |i| i.id == id,
            |issue| {
                issue.closed_at = if status == IssueStatus::Done {
                    issue.closed_at.or_else(|| Some(Utc::now()))
                } else {
                    None
                };
                issue.status = status;
            },
        );
        Ok(())
    }

    async fn assign(&self, id: Uuid, assignee_id: Option<Uuid>) -> Result<(), DomainError> {
        update_in(
            &self.issues,
            |i| i.id == id,
            |issue| issue.assignee_id = assignee_id,
        );
        Ok(())
    }

    async fn set_milestone(&self, id: Uuid, milestone_id: Option<Uuid>) -> Result<(), DomainError> {
        update_in(
            &self.issues,
            |i| i.id == id,
            |issue| issue.milestone_id = milestone_id,
        );
        Ok(())
    }

    async fn close(&self, id: Uuid) -> Result<(), DomainError> {
        update_in(
            &self.issues,
            |i| i.id == id,
            |issue| {
                issue.status = IssueStatus::Done;
                issue.closed_at = Some(Utc::now());
            },
        );
        Ok(())
    }

    async fn reopen(&self, id: Uuid) -> Result<(), DomainError> {
        update_in(
            &self.issues,
            |i| i.id == id,
            |issue| {
                issue.status = IssueStatus::Todo;
                issue.closed_at = None;
            },
        );
        Ok(())
    }

    /// Substring match, not full-text.
    async fn search(
        &self,
        repository_ids: &[Uuid],
        query: &str,
        limit: i64,
    ) -> Result<Vec<Issue>, DomainError> {
        let query = query.to_lowercase();
        Ok(self
            .issues
            .lock()
            .unwrap()
            .iter()
            .filter(|i| {
                repository_ids.contains(&i.repository_id)
                    && (i.title.to_lowercase().contains(&query)
                        || i.description.to_lowercase().contains(&query))
            })
            .take(row_limit(limit))
            .cloned()
            .collect())
    }

    async fn list_assigned_to(
        &self,
        user_id: Uuid,
        repository_ids: &[Uuid],
        limit: i64,
    ) -> Result<Vec<Issue>, DomainError> {
        self.list_assigned_to_calls
            .lock()
            .unwrap()
            .push((user_id, repository_ids.to_vec()));
        let mut issues: Vec<Issue> = filter_in(&self.issues, |i| {
            i.assignee_id == Some(user_id)
                && i.status != IssueStatus::Done
                && repository_ids.contains(&i.repository_id)
        });
        issues.sort_by_key(|i| Reverse(i.created_at));
        issues.truncate(row_limit(limit));
        Ok(issues)
    }

    async fn list_authored_by(
        &self,
        user_id: Uuid,
        repository_ids: &[Uuid],
        limit: i64,
    ) -> Result<Vec<Issue>, DomainError> {
        let mut issues: Vec<Issue> = filter_in(&self.issues, |i| {
            i.author_id == user_id
                && i.status != IssueStatus::Done
                && repository_ids.contains(&i.repository_id)
        });
        issues.sort_by_key(|i| Reverse(i.created_at));
        issues.truncate(row_limit(limit));
        Ok(issues)
    }
}

#[async_trait]
impl IssueCommentPort for FakeIssues {
    async fn add_comment(&self, new_comment: NewIssueComment) -> Result<IssueComment, DomainError> {
        let comment = IssueComment {
            id: Uuid::new_v4(),
            issue_id: new_comment.issue_id,
            author_id: new_comment.author_id,
            body: new_comment.body,
            created_at: Utc::now(),
        };
        self.comments.lock().unwrap().push(comment.clone());
        Ok(comment)
    }

    async fn list_comments(&self, issue_id: Uuid) -> Result<Vec<IssueComment>, DomainError> {
        Ok(filter_in(&self.comments, |c| c.issue_id == issue_id))
    }
}

pub struct FakeLabels {
    labels: Mutex<Vec<Label>>,
    issue_links: Mutex<Vec<(Uuid, Uuid)>>,
    mr_links: Mutex<Vec<(Uuid, Uuid)>>,
}

impl FakeLabels {
    pub fn new(labels: Vec<Label>) -> Self {
        Self {
            labels: Mutex::new(labels),
            issue_links: Mutex::new(vec![]),
            mr_links: Mutex::new(vec![]),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn get(&self, id: Uuid) -> Option<Label> {
        find_in(&self.labels, |l| l.id == id)
    }

    pub fn snapshot(&self) -> Vec<Label> {
        self.labels.lock().unwrap().clone()
    }

    /// The labels linked to `owner_id`, by name.
    fn labels_of(&self, links: &Mutex<Vec<(Uuid, Uuid)>>, owner_id: Uuid) -> Vec<Label> {
        let mut labels: Vec<Label> = self
            .labels_of_each(links, &[owner_id])
            .into_iter()
            .map(|(_, label)| label)
            .collect();
        labels.sort_by(|a, b| a.name.cmp(&b.name));
        labels
    }

    /// `(owner, label)` for every link whose owner is in `owner_ids`, in link order.
    fn labels_of_each(
        &self,
        links: &Mutex<Vec<(Uuid, Uuid)>>,
        owner_ids: &[Uuid],
    ) -> Vec<(Uuid, Label)> {
        let links = links.lock().unwrap();
        let labels = self.labels.lock().unwrap();
        links
            .iter()
            .filter(|(owner, _)| owner_ids.contains(owner))
            .filter_map(|(owner, label_id)| {
                labels
                    .iter()
                    .find(|l| l.id == *label_id)
                    .map(|l| (*owner, l.clone()))
            })
            .collect()
    }
}

#[async_trait]
impl LabelStorePort for FakeLabels {
    async fn create(&self, new_label: NewLabel) -> Result<Label, DomainError> {
        let label = Label {
            id: Uuid::new_v4(),
            name: new_label.name,
            color: new_label.color,
            repository_id: new_label.repository_id,
            group_id: new_label.group_id,
            created_at: Utc::now(),
        };
        self.labels.lock().unwrap().push(label.clone());
        Ok(label)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Label>, DomainError> {
        Ok(find_in(&self.labels, |l| l.id == id))
    }

    async fn update(&self, id: Uuid, name: String, color: String) -> Result<(), DomainError> {
        update_in(
            &self.labels,
            |l| l.id == id,
            |label| {
                label.name = name;
                label.color = color;
            },
        );
        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<(), DomainError> {
        self.labels.lock().unwrap().retain(|l| l.id != id);
        self.issue_links
            .lock()
            .unwrap()
            .retain(|(_, label_id)| *label_id != id);
        self.mr_links
            .lock()
            .unwrap()
            .retain(|(_, label_id)| *label_id != id);
        Ok(())
    }

    async fn list_for_repository(&self, repository_id: Uuid) -> Result<Vec<Label>, DomainError> {
        let mut labels: Vec<Label> =
            filter_in(&self.labels, |l| l.repository_id == Some(repository_id));
        labels.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(labels)
    }

    async fn list_for_group(&self, group_id: Uuid) -> Result<Vec<Label>, DomainError> {
        let mut labels: Vec<Label> = filter_in(&self.labels, |l| l.group_id == Some(group_id));
        labels.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(labels)
    }

    async fn set_labels_for_issue(
        &self,
        issue_id: Uuid,
        label_ids: &[Uuid],
    ) -> Result<(), DomainError> {
        set_links(&self.issue_links, issue_id, label_ids);
        Ok(())
    }

    async fn list_for_issue(&self, issue_id: Uuid) -> Result<Vec<Label>, DomainError> {
        Ok(self.labels_of(&self.issue_links, issue_id))
    }

    async fn list_for_issues(&self, issue_ids: &[Uuid]) -> Result<Vec<(Uuid, Label)>, DomainError> {
        Ok(self.labels_of_each(&self.issue_links, issue_ids))
    }

    async fn set_labels_for_merge_request(
        &self,
        merge_request_id: Uuid,
        label_ids: &[Uuid],
    ) -> Result<(), DomainError> {
        set_links(&self.mr_links, merge_request_id, label_ids);
        Ok(())
    }

    async fn list_for_merge_request(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<Label>, DomainError> {
        Ok(self.labels_of(&self.mr_links, merge_request_id))
    }

    async fn list_for_merge_requests(
        &self,
        merge_request_ids: &[Uuid],
    ) -> Result<Vec<(Uuid, Label)>, DomainError> {
        Ok(self.labels_of_each(&self.mr_links, merge_request_ids))
    }
}

/// Replaces everything linked to `owner_id`. A repeated label id gives one link, like the join table's primary key.
fn set_links(links: &Mutex<Vec<(Uuid, Uuid)>>, owner_id: Uuid, label_ids: &[Uuid]) {
    let mut links = links.lock().unwrap();
    links.retain(|(owner, _)| *owner != owner_id);
    let mut seen = HashSet::new();
    links.extend(
        label_ids
            .iter()
            .copied()
            .filter(|id| seen.insert(*id))
            .map(|label_id| (owner_id, label_id)),
    );
}

pub struct FakeMilestones {
    milestones: Mutex<Vec<Milestone>>,
}

impl FakeMilestones {
    pub fn new(milestones: Vec<Milestone>) -> Self {
        Self {
            milestones: Mutex::new(milestones),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    pub fn get(&self, id: Uuid) -> Option<Milestone> {
        find_in(&self.milestones, |m| m.id == id)
    }

    pub fn snapshot(&self) -> Vec<Milestone> {
        self.milestones.lock().unwrap().clone()
    }
}

#[async_trait]
impl MilestoneStorePort for FakeMilestones {
    async fn create(&self, new_milestone: NewMilestone) -> Result<Milestone, DomainError> {
        let milestone = Milestone {
            id: Uuid::new_v4(),
            title: new_milestone.title,
            description: new_milestone.description,
            due_date: new_milestone.due_date,
            state: MilestoneState::Open,
            repository_id: new_milestone.repository_id,
            group_id: new_milestone.group_id,
            created_at: Utc::now(),
        };
        self.milestones.lock().unwrap().push(milestone.clone());
        Ok(milestone)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Milestone>, DomainError> {
        Ok(find_in(&self.milestones, |m| m.id == id))
    }

    async fn update(
        &self,
        id: Uuid,
        title: String,
        description: String,
        due_date: Option<DateTime<Utc>>,
        state: MilestoneState,
    ) -> Result<(), DomainError> {
        update_in(
            &self.milestones,
            |m| m.id == id,
            |milestone| {
                milestone.title = title;
                milestone.description = description;
                milestone.due_date = due_date;
                milestone.state = state;
            },
        );
        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<(), DomainError> {
        self.milestones.lock().unwrap().retain(|m| m.id != id);
        Ok(())
    }

    async fn list_for_repository(
        &self,
        repository_id: Uuid,
    ) -> Result<Vec<Milestone>, DomainError> {
        let mut milestones: Vec<Milestone> =
            filter_in(&self.milestones, |m| m.repository_id == Some(repository_id));
        milestones.sort_by(|a, b| a.title.cmp(&b.title));
        Ok(milestones)
    }

    async fn list_for_group(&self, group_id: Uuid) -> Result<Vec<Milestone>, DomainError> {
        let mut milestones: Vec<Milestone> =
            filter_in(&self.milestones, |m| m.group_id == Some(group_id));
        milestones.sort_by(|a, b| a.title.cmp(&b.title));
        Ok(milestones)
    }
}
