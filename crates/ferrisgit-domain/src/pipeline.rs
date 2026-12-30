use crate::text_limits::Page;
use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::error::DomainError;
use crate::settings::ExecutionEngine;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PipelineStatus {
    Pending,
    Running,
    Success,
    Failed,
    Canceled,
}

impl PipelineStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            PipelineStatus::Pending => "pending",
            PipelineStatus::Running => "running",
            PipelineStatus::Success => "success",
            PipelineStatus::Failed => "failed",
            PipelineStatus::Canceled => "canceled",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "pending" => Ok(PipelineStatus::Pending),
            "running" => Ok(PipelineStatus::Running),
            "success" => Ok(PipelineStatus::Success),
            "failed" => Ok(PipelineStatus::Failed),
            "canceled" => Ok(PipelineStatus::Canceled),
            other => Err(DomainError::Validation(format!(
                "unknown pipeline status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Pipeline {
    pub id: Uuid,
    pub repository_id: Uuid,
    pub commit_sha: String,
    pub execution_engine: ExecutionEngine,
    pub status: PipelineStatus,
    pub triggered_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    /// Why the pipeline file couldn't become jobs. Only set on a `Failed` pipeline with no jobs.
    pub error: Option<String>,
    /// Set on a merge request pipeline, which runs on the source branch merged into the target one.
    pub merge_request: Option<MergeRequestPipeline>,
    /// The branch or tag a pushed pipeline runs for. `None` on a merge request pipeline, and on one created before it was
    /// recorded.
    #[serde(skip)]
    pub git_ref: Option<PipelineRef>,
    /// The pipeline this one runs again. `None` too once that one was deleted, with the account that had started it.
    #[serde(skip)]
    pub rerun_of: Option<Uuid>,
    #[serde(skip)]
    pub source: PipelineSource,
    #[serde(skip)]
    pub workflow: PipelineWorkflow,
}

/// The pipeline file a pipeline ran: the main one, or a workflow under `.ferrisgit/workflows/`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PipelineWorkflow {
    /// The workflow's key, the name of its file without `.yml`. `None` for the main pipeline file.
    pub key: Option<String>,
    /// The `name` its file gave it, at that commit.
    pub name: Option<String>,
}

/// The branch or tag a pipeline was created for.
/// What started a pipeline. The names are GitLab's `CI_PIPELINE_SOURCE`, which the jobs receive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PipelineSource {
    /// A push, a merge or a release tag.
    #[default]
    Push,
    MergeRequest,
    /// Someone, from the interface, the API or `fgit`.
    Web,
    /// A [schedule](crate::pipeline_schedule), or someone who ran one at once. `None` once the schedule is deleted.
    Schedule(Option<Uuid>),
}

impl PipelineSource {
    /// The schedule that started the pipeline, if it still exists.
    pub fn schedule_id(&self) -> Option<Uuid> {
        match self {
            Self::Schedule(id) => *id,
            _ => None,
        }
    }

    /// No push started it: nothing was pushed, so the `changes` of a rule can't be read and are taken as met.
    pub fn is_without_push(&self) -> bool {
        matches!(self, Self::Web | Self::Schedule(_))
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Push => "push",
            Self::MergeRequest => "merge_request_event",
            Self::Web => "web",
            Self::Schedule(_) => "schedule",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "push" => Ok(Self::Push),
            "merge_request_event" => Ok(Self::MergeRequest),
            "web" => Ok(Self::Web),
            "schedule" => Ok(Self::Schedule(None)),
            other => Err(DomainError::Validation(format!(
                "unknown pipeline source: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineRef {
    Branch(String),
    Tag(String),
}

impl PipelineRef {
    pub fn name(&self) -> &str {
        match self {
            Self::Branch(name) | Self::Tag(name) => name,
        }
    }

    /// How the store records the kind: `branch` or `tag`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Branch(_) => "branch",
            Self::Tag(_) => "tag",
        }
    }

    /// The other way round from `kind` and `name`.
    pub fn parse(kind: &str, name: String) -> Result<Self, DomainError> {
        match kind {
            "branch" => Ok(Self::Branch(name)),
            "tag" => Ok(Self::Tag(name)),
            other => Err(DomainError::Validation(format!(
                "unknown pipeline ref kind: {other}"
            ))),
        }
    }
}

/// What a merge request pipeline ran on: `commit_sha` is the merge of the two branches, a commit no branch points to,
/// and `source_sha` the tip of the source branch it was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MergeRequestPipeline {
    pub merge_request_id: Uuid,
    pub source_sha: String,
}

pub struct NewPipeline {
    pub repository_id: Uuid,
    pub commit_sha: String,
    pub execution_engine: ExecutionEngine,
    pub triggered_by: Uuid,
    pub merge_request: Option<MergeRequestPipeline>,
    pub git_ref: Option<PipelineRef>,
    pub rerun_of: Option<Uuid>,
    pub source: PipelineSource,
    /// Set by whoever started the pipeline by hand, for its jobs. Not secret: anyone who can read the pipeline sees them.
    pub variables: BTreeMap<String, String>,
    pub workflow: PipelineWorkflow,
}

impl PipelineStatus {
    /// Whether the pipeline can still change: `Pending` or `Running`.
    pub fn is_active(&self) -> bool {
        matches!(self, PipelineStatus::Pending | PipelineStatus::Running)
    }
}

#[async_trait]
pub trait PipelineStorePort: Send + Sync {
    async fn create(&self, new_pipeline: NewPipeline) -> Result<Pipeline, DomainError>;
    /// A pipeline that is already failed and finished because its file is invalid, `error` being the parser's message.
    async fn create_failed(
        &self,
        new_pipeline: NewPipeline,
        error: &str,
    ) -> Result<Pipeline, DomainError>;
    async fn find_by_id(&self, id: Uuid) -> Result<Option<Pipeline>, DomainError>;
    async fn list_for_repository(
        &self,
        repository_id: Uuid,
        page: Page,
    ) -> Result<Vec<Pipeline>, DomainError>;
    async fn update_status(&self, id: Uuid, status: PipelineStatus) -> Result<(), DomainError>;
    /// `Pending` to `Running`, and only from `Pending`: a finished or canceled pipeline stays as it is. `true` if it changed,
    /// so the event is published once.
    async fn mark_running(&self, id: Uuid) -> Result<bool, DomainError>;
    /// A finished pipeline back to `Running`, when someone starts one of its manual jobs. `false` if it wasn't finished.
    async fn reopen(&self, id: Uuid) -> Result<bool, DomainError>;
    /// Records that only a Maintainer could have chosen what the pipeline runs: until then its jobs never get the
    /// protected CI variables.
    async fn trust(&self, id: Uuid) -> Result<(), DomainError>;
    async fn is_trusted(&self, id: Uuid) -> Result<bool, DomainError>;
    /// The variables the pipeline was started with, by key.
    async fn variables(&self, id: Uuid) -> Result<BTreeMap<String, String>, DomainError>;
    async fn count_created_since(&self, since: DateTime<Utc>) -> Result<i64, DomainError>;
    /// The pipelines of the repository that wait or run.
    async fn count_active(&self, repository_id: Uuid) -> Result<i64, DomainError>;
    /// The pipelines of a merge request, newest first.
    async fn list_for_merge_request(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<Pipeline>, DomainError>;
    /// For each merge request that has a pipeline, the one that says how it stands: of those of its newest source
    /// commit, the worst.
    async fn latest_for_merge_requests(
        &self,
        merge_request_ids: &[Uuid],
    ) -> Result<Vec<Pipeline>, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_through_its_string_form() {
        assert_eq!(
            PipelineStatus::parse("running").unwrap(),
            PipelineStatus::Running
        );
        assert_eq!(PipelineStatus::Success.as_str(), "success");
    }

    #[test]
    fn source_round_trips_through_its_string_form() {
        for source in [
            PipelineSource::Push,
            PipelineSource::MergeRequest,
            PipelineSource::Web,
            PipelineSource::Schedule(None),
        ] {
            assert_eq!(PipelineSource::parse(source.as_str()).unwrap(), source);
        }
        assert_eq!(
            PipelineSource::Schedule(Some(Uuid::nil())).as_str(),
            "schedule"
        );
        assert!(PipelineSource::parse("api").is_err());
    }

    #[test]
    fn parsing_an_unknown_status_is_a_validation_error() {
        assert!(matches!(
            PipelineStatus::parse("bogus"),
            Err(DomainError::Validation(_))
        ));
    }
}
