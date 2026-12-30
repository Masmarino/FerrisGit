use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::Utc;
use ferrisgit_domain::branch::{BranchInfo, BranchReaderPort};
use ferrisgit_domain::diff::{DiffReaderPort, FileDiff};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::merge_request::{
    MergeRequest, MergeRequestReview, MergeRequestReviewPort, MergeRequestStatus,
    MergeRequestStorePort, NewMergeRequest, ReviewDecision,
};
use ferrisgit_domain::merge_request_comment::{
    MergeRequestComment, MergeRequestCommentPort, NewMergeRequestComment,
};
use ferrisgit_domain::merge_request_event::{
    MergeRequestEvent, MergeRequestEventPort, NewMergeRequestEvent,
};
use uuid::Uuid;

use super::{filter_in, find_in, row_limit, update_in};

pub struct FakeMergeRequests {
    merge_requests: Mutex<Vec<MergeRequest>>,
    comments: Mutex<Vec<MergeRequestComment>>,
    reviews: Mutex<Vec<MergeRequestReview>>,
    pushers: Mutex<Vec<Uuid>>,
    list_awaiting_review_by_calls: Mutex<Vec<(Uuid, Vec<Uuid>)>>,
}

impl FakeMergeRequests {
    pub fn new(merge_requests: Vec<MergeRequest>) -> Self {
        Self {
            merge_requests: Mutex::new(merge_requests),
            comments: Mutex::new(vec![]),
            reviews: Mutex::new(vec![]),
            pushers: Mutex::new(vec![]),
            list_awaiting_review_by_calls: Mutex::new(vec![]),
        }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }

    /// Seeds review rows directly, skipping `upsert_review`'s overwrite rules and timestamps.
    pub fn with_reviews(self, reviews: Vec<MergeRequestReview>) -> Self {
        *self.reviews.lock().unwrap() = reviews;
        self
    }

    /// Who pushed to the merge requests, whichever it is.
    pub fn with_pushers(self, pushers: Vec<Uuid>) -> Self {
        *self.pushers.lock().unwrap() = pushers;
        self
    }

    pub fn with_comments(self, comments: Vec<MergeRequestComment>) -> Self {
        *self.comments.lock().unwrap() = comments;
        self
    }

    pub fn seed_comment(&self, comment: MergeRequestComment) {
        self.comments.lock().unwrap().push(comment);
    }

    pub fn get(&self, id: Uuid) -> Option<MergeRequest> {
        find_in(&self.merge_requests, |m| m.id == id)
    }

    pub fn snapshot(&self) -> Vec<MergeRequest> {
        self.merge_requests.lock().unwrap().clone()
    }

    pub fn reviews_snapshot(&self) -> Vec<MergeRequestReview> {
        self.reviews.lock().unwrap().clone()
    }

    /// Records calls to check the scoping a use case passed down.
    pub fn list_awaiting_review_by_calls(&self) -> Vec<(Uuid, Vec<Uuid>)> {
        self.list_awaiting_review_by_calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl MergeRequestStorePort for FakeMergeRequests {
    async fn create(&self, new_mr: NewMergeRequest) -> Result<MergeRequest, DomainError> {
        let mr = MergeRequest {
            id: Uuid::new_v4(),
            repository_id: new_mr.repository_id,
            author_id: Some(new_mr.author_id),
            source_branch: new_mr.source_branch,
            target_branch: new_mr.target_branch,
            title: new_mr.title,
            description: new_mr.description,
            status: MergeRequestStatus::Open,
            merge_commit_sha: None,
            milestone_id: None,
            created_at: Utc::now(),
            closed_at: None,
        };
        self.merge_requests.lock().unwrap().push(mr.clone());
        Ok(mr)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<MergeRequest>, DomainError> {
        Ok(find_in(&self.merge_requests, |m| m.id == id))
    }

    /// Filters by `milestone_id` only. There's no merge-request-label association here, so a non-empty `label_ids` narrows
    /// to nothing.
    async fn list_for_repository_filtered(
        &self,
        repository_id: Uuid,
        label_ids: Option<Vec<Uuid>>,
        milestone_id: Option<Uuid>,
        _page: ferrisgit_domain::text_limits::Page,
    ) -> Result<Vec<MergeRequest>, DomainError> {
        if label_ids.is_some_and(|ids| !ids.is_empty()) {
            return Ok(vec![]);
        }
        let mut mrs: Vec<MergeRequest> = filter_in(&self.merge_requests, |m| {
            m.repository_id == repository_id
                && milestone_id.is_none_or(|mid| m.milestone_id == Some(mid))
        });
        mrs.sort_by_key(|m| Reverse(m.created_at));
        Ok(mrs)
    }

    async fn update_fields(
        &self,
        id: Uuid,
        title: String,
        description: String,
    ) -> Result<(), DomainError> {
        update_in(
            &self.merge_requests,
            |m| m.id == id,
            |mr| {
                mr.title = title;
                mr.description = description;
            },
        );
        Ok(())
    }

    async fn set_milestone(&self, id: Uuid, milestone_id: Option<Uuid>) -> Result<(), DomainError> {
        update_in(
            &self.merge_requests,
            |m| m.id == id,
            |mr| mr.milestone_id = milestone_id,
        );
        Ok(())
    }

    /// `Conflict` unless the merge request exists and is open, like the real `AND status = 'open'`.
    async fn mark_merged(&self, id: Uuid, merge_commit_sha: &str) -> Result<(), DomainError> {
        let mut merge_requests = self.merge_requests.lock().unwrap();
        match merge_requests
            .iter_mut()
            .find(|m| m.id == id && m.status == MergeRequestStatus::Open)
        {
            Some(mr) => {
                mr.status = MergeRequestStatus::Merged;
                mr.merge_commit_sha = Some(merge_commit_sha.to_string());
                mr.closed_at = Some(Utc::now());
                Ok(())
            }
            None => Err(DomainError::Conflict(
                "merge request is no longer open".to_string(),
            )),
        }
    }

    async fn mark_closed(&self, id: Uuid) -> Result<(), DomainError> {
        let mut merge_requests = self.merge_requests.lock().unwrap();
        match merge_requests
            .iter_mut()
            .find(|m| m.id == id && m.status == MergeRequestStatus::Open)
        {
            Some(mr) => {
                mr.status = MergeRequestStatus::Closed;
                mr.closed_at = Some(Utc::now());
                Ok(())
            }
            None => Err(DomainError::Conflict(
                "merge request is no longer open".to_string(),
            )),
        }
    }

    /// Substring match, not full-text.
    async fn search(
        &self,
        repository_ids: &[Uuid],
        query: &str,
        limit: i64,
    ) -> Result<Vec<MergeRequest>, DomainError> {
        let query = query.to_lowercase();
        Ok(self
            .merge_requests
            .lock()
            .unwrap()
            .iter()
            .filter(|m| {
                repository_ids.contains(&m.repository_id)
                    && (m.title.to_lowercase().contains(&query)
                        || m.description.to_lowercase().contains(&query))
            })
            .take(row_limit(limit))
            .cloned()
            .collect())
    }

    async fn list_authored_by(
        &self,
        user_id: Uuid,
        repository_ids: &[Uuid],
        limit: i64,
    ) -> Result<Vec<MergeRequest>, DomainError> {
        let mut mrs: Vec<MergeRequest> = filter_in(&self.merge_requests, |m| {
            m.author_id == Some(user_id)
                && m.status == MergeRequestStatus::Open
                && repository_ids.contains(&m.repository_id)
        });
        mrs.sort_by_key(|m| Reverse(m.created_at));
        mrs.truncate(row_limit(limit));
        Ok(mrs)
    }

    /// Any review by the user excludes the merge request whatever its `source_sha`: staleness only matters at merge time.
    async fn list_awaiting_review_by(
        &self,
        user_id: Uuid,
        repository_ids: &[Uuid],
        limit: i64,
    ) -> Result<Vec<MergeRequest>, DomainError> {
        self.list_awaiting_review_by_calls
            .lock()
            .unwrap()
            .push((user_id, repository_ids.to_vec()));
        let reviewed_by_user: HashSet<Uuid> = self
            .reviews
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.user_id == user_id)
            .map(|r| r.merge_request_id)
            .collect();
        let mut mrs: Vec<MergeRequest> = filter_in(&self.merge_requests, |m| {
            m.status == MergeRequestStatus::Open
                && m.author_id != Some(user_id)
                && repository_ids.contains(&m.repository_id)
                && !reviewed_by_user.contains(&m.id)
        });
        mrs.sort_by_key(|m| Reverse(m.created_at));
        mrs.truncate(row_limit(limit));
        Ok(mrs)
    }
}

#[async_trait]
impl MergeRequestCommentPort for FakeMergeRequests {
    async fn add_comment(
        &self,
        new_comment: NewMergeRequestComment,
    ) -> Result<MergeRequestComment, DomainError> {
        let (file_path, line_number, end_line, side, anchor_content) = match new_comment.anchor {
            Some(a) => (
                Some(a.file_path),
                Some(a.line_number),
                a.end_line,
                Some(a.side),
                Some(a.anchor_content),
            ),
            None => (None, None, None, None, None),
        };
        let comment = MergeRequestComment {
            id: Uuid::new_v4(),
            merge_request_id: new_comment.merge_request_id,
            author_id: Some(new_comment.author_id),
            body: new_comment.body,
            created_at: Utc::now(),
            reply_to_id: new_comment.reply_to_id,
            file_path,
            line_number,
            side,
            anchor_content,
            resolved: false,
            end_line,
            suggested_content: new_comment.suggested_content,
            applied_at: None,
            applied_commit_sha: None,
        };
        self.comments.lock().unwrap().push(comment.clone());
        Ok(comment)
    }

    async fn list_comments(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<MergeRequestComment>, DomainError> {
        let mut comments: Vec<MergeRequestComment> =
            filter_in(&self.comments, |c| c.merge_request_id == merge_request_id);
        comments.sort_by_key(|c| c.created_at);
        Ok(comments)
    }

    async fn set_comment_resolved(
        &self,
        comment_id: Uuid,
        resolved: bool,
    ) -> Result<(), DomainError> {
        let mut comments = self.comments.lock().unwrap();
        let comment = comments
            .iter_mut()
            .find(|c| c.id == comment_id)
            .ok_or_else(|| DomainError::NotFound("comment".to_string()))?;
        comment.resolved = resolved;
        Ok(())
    }

    async fn mark_comment_applied(
        &self,
        comment_id: Uuid,
        commit_sha: &str,
    ) -> Result<MergeRequestComment, DomainError> {
        let mut comments = self.comments.lock().unwrap();
        let comment = comments
            .iter_mut()
            .find(|c| c.id == comment_id)
            .ok_or_else(|| DomainError::NotFound("comment".to_string()))?;
        comment.applied_at = Some(Utc::now());
        comment.applied_commit_sha = Some(commit_sha.to_string());
        Ok(comment.clone())
    }
}

#[async_trait]
impl MergeRequestReviewPort for FakeMergeRequests {
    /// `username` is always "someone" since there's no `UserRepositoryPort` here. Seed reviews with `with_reviews` for a
    /// specific one.
    async fn upsert_review(
        &self,
        merge_request_id: Uuid,
        user_id: Uuid,
        decision: ReviewDecision,
        source_sha: &str,
    ) -> Result<MergeRequestReview, DomainError> {
        let mut reviews = self.reviews.lock().unwrap();
        if let Some(existing) = reviews
            .iter_mut()
            .find(|r| r.merge_request_id == merge_request_id && r.user_id == user_id)
        {
            existing.decision = decision;
            existing.source_sha = source_sha.to_string();
            existing.created_at = Utc::now();
            return Ok(existing.clone());
        }
        let review = MergeRequestReview {
            merge_request_id,
            user_id,
            username: "someone".to_string(),
            decision,
            source_sha: source_sha.to_string(),
            created_at: Utc::now(),
        };
        reviews.push(review.clone());
        Ok(review)
    }

    async fn list_reviews(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<MergeRequestReview>, DomainError> {
        let mut reviews: Vec<MergeRequestReview> =
            filter_in(&self.reviews, |r| r.merge_request_id == merge_request_id);
        reviews.sort_by_key(|r| r.created_at);
        Ok(reviews)
    }

    async fn pushers(&self, _merge_request_id: Uuid) -> Result<Vec<Uuid>, DomainError> {
        Ok(self.pushers.lock().unwrap().clone())
    }
}

pub struct FakeDiffReader {
    diffs: Vec<FileDiff>,
}

impl FakeDiffReader {
    pub fn new(diffs: Vec<FileDiff>) -> Self {
        Self { diffs }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }
}

#[async_trait]
impl DiffReaderPort for FakeDiffReader {
    async fn diff_branches(
        &self,
        _repository_disk_path: &str,
        _source_branch: &str,
        _target_branch: &str,
    ) -> Result<Vec<FileDiff>, DomainError> {
        Ok(self.diffs.clone())
    }
}

pub struct FakeBranchReader {
    branches: Vec<BranchInfo>,
}

impl FakeBranchReader {
    pub fn new(branches: Vec<BranchInfo>) -> Self {
        Self { branches }
    }

    pub fn empty() -> Self {
        Self::new(vec![])
    }
}

#[async_trait]
impl BranchReaderPort for FakeBranchReader {
    async fn list_branches(
        &self,
        _repository_disk_path: &str,
    ) -> Result<Vec<BranchInfo>, DomainError> {
        Ok(self.branches.clone())
    }
}

/// In-memory `MergeRequestEventPort`. `failing()` returns one that fails every method with `Infrastructure`, to check
/// that best-effort callers swallow the error.
#[derive(Default)]
pub struct FakeMergeRequestEvents {
    events: Mutex<Vec<MergeRequestEvent>>,
    head_shas: Mutex<HashMap<Uuid, String>>,
    fail: bool,
}

impl FakeMergeRequestEvents {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn failing() -> Self {
        Self {
            fail: true,
            ..Self::default()
        }
    }

    pub fn snapshot(&self) -> Vec<MergeRequestEvent> {
        self.events.lock().unwrap().clone()
    }

    fn check(&self) -> Result<(), DomainError> {
        if self.fail {
            Err(DomainError::Infrastructure(
                "fake merge request event store is failing".to_string(),
            ))
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl MergeRequestEventPort for FakeMergeRequestEvents {
    async fn record(&self, event: NewMergeRequestEvent) -> Result<MergeRequestEvent, DomainError> {
        self.check()?;
        let recorded = MergeRequestEvent {
            id: Uuid::new_v4(),
            merge_request_id: event.merge_request_id,
            actor_id: event.actor_id,
            kind: event.kind,
            payload: event.payload,
            created_at: Utc::now(),
        };
        self.events.lock().unwrap().push(recorded.clone());
        Ok(recorded)
    }

    async fn list(&self, merge_request_id: Uuid) -> Result<Vec<MergeRequestEvent>, DomainError> {
        self.check()?;
        let mut events: Vec<MergeRequestEvent> =
            filter_in(&self.events, |e| e.merge_request_id == merge_request_id);
        events.sort_by_key(|e| (e.created_at, e.id));
        Ok(events)
    }

    async fn head_sha(&self, merge_request_id: Uuid) -> Result<Option<String>, DomainError> {
        self.check()?;
        Ok(self
            .head_shas
            .lock()
            .unwrap()
            .get(&merge_request_id)
            .cloned())
    }

    async fn set_head_sha(&self, merge_request_id: Uuid, sha: &str) -> Result<(), DomainError> {
        self.check()?;
        self.head_shas
            .lock()
            .unwrap()
            .insert(merge_request_id, sha.to_string());
        Ok(())
    }
}
