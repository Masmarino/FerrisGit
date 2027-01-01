use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::error::DomainError;

#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub id: Uuid,
    pub name: String,
    pub color: String,
    pub repository_id: Option<Uuid>,
    pub group_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

impl Label {
    /// `priority` for `Priority/High`: what comes before the last slash, for comparison. `None` for a plain label, such as
    /// `UI / UX`, whose slash has a space beside it.
    pub fn scope(&self) -> Option<String> {
        let (scope, value) = self.name.trim().rsplit_once('/')?;
        let separates = !scope.is_empty()
            && !value.is_empty()
            && !scope.ends_with(char::is_whitespace)
            && !value.starts_with(char::is_whitespace);
        separates.then(|| scope.to_lowercase())
    }
}

/// The labels something has once `wanted` are set, in their order: at most one per scope among those a new one is in, the
/// last added. Two that were already there together stay.
pub fn one_per_scope(wanted: &[Label], current: &[Label]) -> Vec<Uuid> {
    let is_new = |label: &Label| current.iter().all(|known| known.id != label.id);
    wanted
        .iter()
        .filter(|label| {
            let Some(scope) = label.scope() else {
                return true;
            };
            wanted
                .iter()
                .rfind(|other| is_new(other) && other.scope().as_ref() == Some(&scope))
                .is_none_or(|added| added.id == label.id)
        })
        .map(|label| label.id)
        .collect()
}

pub struct NewLabel {
    pub name: String,
    pub color: String,
    pub repository_id: Option<Uuid>,
    pub group_id: Option<Uuid>,
}

/// A label belongs to exactly one of `repository_id` / `group_id`, which the store enforces. Scope checks at assignment
/// time live in the use cases.
#[async_trait]
pub trait LabelStorePort: Send + Sync {
    async fn create(&self, new_label: NewLabel) -> Result<Label, DomainError>;
    async fn find_by_id(&self, id: Uuid) -> Result<Option<Label>, DomainError>;
    async fn update(&self, id: Uuid, name: String, color: String) -> Result<(), DomainError>;
    async fn delete(&self, id: Uuid) -> Result<(), DomainError>;
    async fn list_for_repository(&self, repository_id: Uuid) -> Result<Vec<Label>, DomainError>;
    async fn list_for_group(&self, group_id: Uuid) -> Result<Vec<Label>, DomainError>;

    async fn set_labels_for_issue(
        &self,
        issue_id: Uuid,
        label_ids: &[Uuid],
    ) -> Result<(), DomainError>;
    async fn list_for_issue(&self, issue_id: Uuid) -> Result<Vec<Label>, DomainError>;
    /// Batched `list_for_issue` to render label chips on a list without a query per row, as `(issue_id, label)` pairs.
    async fn list_for_issues(&self, issue_ids: &[Uuid]) -> Result<Vec<(Uuid, Label)>, DomainError>;

    async fn set_labels_for_merge_request(
        &self,
        merge_request_id: Uuid,
        label_ids: &[Uuid],
    ) -> Result<(), DomainError>;
    async fn list_for_merge_request(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<Label>, DomainError>;
    async fn list_for_merge_requests(
        &self,
        merge_request_ids: &[Uuid],
    ) -> Result<Vec<(Uuid, Label)>, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::Mutex;

    struct FakeLabels {
        labels: Mutex<Vec<Label>>,
        issue_links: Mutex<Vec<(Uuid, Uuid)>>,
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
            Ok(self
                .labels
                .lock()
                .unwrap()
                .iter()
                .find(|l| l.id == id)
                .cloned())
        }
        async fn update(&self, id: Uuid, name: String, color: String) -> Result<(), DomainError> {
            let mut labels = self.labels.lock().unwrap();
            let Some(label) = labels.iter_mut().find(|l| l.id == id) else {
                return Err(DomainError::NotFound("label".to_string()));
            };
            label.name = name;
            label.color = color;
            Ok(())
        }
        async fn delete(&self, id: Uuid) -> Result<(), DomainError> {
            self.labels.lock().unwrap().retain(|l| l.id != id);
            self.issue_links
                .lock()
                .unwrap()
                .retain(|(_, label_id)| *label_id != id);
            Ok(())
        }
        async fn list_for_repository(
            &self,
            repository_id: Uuid,
        ) -> Result<Vec<Label>, DomainError> {
            Ok(self
                .labels
                .lock()
                .unwrap()
                .iter()
                .filter(|l| l.repository_id == Some(repository_id))
                .cloned()
                .collect())
        }
        async fn list_for_group(&self, group_id: Uuid) -> Result<Vec<Label>, DomainError> {
            Ok(self
                .labels
                .lock()
                .unwrap()
                .iter()
                .filter(|l| l.group_id == Some(group_id))
                .cloned()
                .collect())
        }
        async fn set_labels_for_issue(
            &self,
            issue_id: Uuid,
            label_ids: &[Uuid],
        ) -> Result<(), DomainError> {
            let mut links = self.issue_links.lock().unwrap();
            links.retain(|(i, _)| *i != issue_id);
            links.extend(label_ids.iter().map(|label_id| (issue_id, *label_id)));
            Ok(())
        }
        async fn list_for_issue(&self, issue_id: Uuid) -> Result<Vec<Label>, DomainError> {
            let links = self.issue_links.lock().unwrap();
            let labels = self.labels.lock().unwrap();
            Ok(links
                .iter()
                .filter(|(i, _)| *i == issue_id)
                .filter_map(|(_, label_id)| labels.iter().find(|l| l.id == *label_id).cloned())
                .collect())
        }
        async fn list_for_issues(
            &self,
            issue_ids: &[Uuid],
        ) -> Result<Vec<(Uuid, Label)>, DomainError> {
            let links = self.issue_links.lock().unwrap();
            let labels = self.labels.lock().unwrap();
            Ok(links
                .iter()
                .filter(|(i, _)| issue_ids.contains(i))
                .filter_map(|(i, label_id)| {
                    labels
                        .iter()
                        .find(|l| l.id == *label_id)
                        .map(|l| (*i, l.clone()))
                })
                .collect())
        }
        async fn set_labels_for_merge_request(
            &self,
            _merge_request_id: Uuid,
            _label_ids: &[Uuid],
        ) -> Result<(), DomainError> {
            unimplemented!("not exercised by this fake's tests")
        }
        async fn list_for_merge_request(
            &self,
            _merge_request_id: Uuid,
        ) -> Result<Vec<Label>, DomainError> {
            unimplemented!("not exercised by this fake's tests")
        }
        async fn list_for_merge_requests(
            &self,
            _merge_request_ids: &[Uuid],
        ) -> Result<Vec<(Uuid, Label)>, DomainError> {
            unimplemented!("not exercised by this fake's tests")
        }
    }

    fn named(name: &str) -> Label {
        Label {
            id: Uuid::new_v4(),
            name: name.to_string(),
            color: "#dc2626".to_string(),
            repository_id: Some(Uuid::new_v4()),
            group_id: None,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn a_scope_is_before_the_last_slash() {
        let scope = |name| named(name).scope();
        assert_eq!(scope("Priority/High").as_deref(), Some("priority"));
        assert_eq!(scope(" Team/Backend/API ").as_deref(), Some("team/backend"));
        for plain in [
            "bug", "UI / UX", "UI/ UX", "UI /UX", "/high", "high/", "/", "",
        ] {
            assert_eq!(scope(plain), None, "{plain}");
        }
    }

    #[test]
    fn a_new_label_replaces_the_one_of_its_scope() {
        let [low, high, top] = ["Priority/Low", "priority/High", "Priority/Top"].map(named);
        let [bug, team] = ["bug", "Team/API"].map(named);
        let set = |wanted: &[&Label], current: &[&Label]| {
            let owned = |labels: &[&Label]| labels.iter().copied().cloned().collect::<Vec<_>>();
            one_per_scope(&owned(wanted), &owned(current))
        };

        assert_eq!(
            set(&[&high, &low, &bug, &team], &[&low, &bug]),
            [high.id, bug.id, team.id]
        );
        assert_eq!(set(&[&low, &high, &top], &[&low]), [top.id]);
        assert_eq!(
            set(&[&low, &high, &bug], &[&low, &high]),
            [low.id, high.id, bug.id]
        );
        assert_eq!(set(&[&high, &high], &[]), [high.id, high.id]);
    }

    #[tokio::test]
    async fn setting_an_issues_labels_replaces_the_previous_set() {
        let store: Arc<dyn LabelStorePort> = Arc::new(FakeLabels {
            labels: Mutex::new(vec![]),
            issue_links: Mutex::new(vec![]),
        });
        let repository_id = Uuid::new_v4();
        let bug = store
            .create(NewLabel {
                name: "Bug".to_string(),
                color: "#dc2626".to_string(),
                repository_id: Some(repository_id),
                group_id: None,
            })
            .await
            .unwrap();
        let feature = store
            .create(NewLabel {
                name: "Feature".to_string(),
                color: "#16a34a".to_string(),
                repository_id: Some(repository_id),
                group_id: None,
            })
            .await
            .unwrap();
        let issue_id = Uuid::new_v4();

        store
            .set_labels_for_issue(issue_id, &[bug.id, feature.id])
            .await
            .unwrap();
        assert_eq!(store.list_for_issue(issue_id).await.unwrap().len(), 2);

        store
            .set_labels_for_issue(issue_id, &[bug.id])
            .await
            .unwrap();
        let labels = store.list_for_issue(issue_id).await.unwrap();
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].id, bug.id);
    }

    #[tokio::test]
    async fn deleting_a_label_removes_it_from_every_issue() {
        let store: Arc<dyn LabelStorePort> = Arc::new(FakeLabels {
            labels: Mutex::new(vec![]),
            issue_links: Mutex::new(vec![]),
        });
        let repository_id = Uuid::new_v4();
        let bug = store
            .create(NewLabel {
                name: "Bug".to_string(),
                color: "#dc2626".to_string(),
                repository_id: Some(repository_id),
                group_id: None,
            })
            .await
            .unwrap();
        let issue_id = Uuid::new_v4();
        store
            .set_labels_for_issue(issue_id, &[bug.id])
            .await
            .unwrap();

        store.delete(bug.id).await.unwrap();

        assert!(store.list_for_issue(issue_id).await.unwrap().is_empty());
        assert!(store.find_by_id(bug.id).await.unwrap().is_none());
    }
}
