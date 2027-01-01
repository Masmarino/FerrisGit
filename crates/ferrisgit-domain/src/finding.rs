//! What an analysis of the code finds, and how it is followed from one commit to the next: a branch keeps the findings of
//! its last scan, its baseline, and a merge request is compared with the one of its target branch.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::DomainError;
use crate::text_limits::Page;

/// The most findings kept of one analysis.
pub const MAX_FINDINGS: usize = 5000;
/// The most findings of one analysis a branch keeps, those closed included.
pub const MAX_KEPT: i64 = 10_000;

/// How long a closed finding is remembered: one that comes back later is new.
pub const CLOSED_KEPT: Duration = Duration::days(180);
/// How far behind the last scan of its repository a baseline may be: its branch is gone, or nothing analyses it any more.
pub const BASELINE_KEPT: Duration = Duration::days(90);
/// How long the findings of a merge request are kept once it is merged or closed.
pub const MERGED_KEPT: Duration = Duration::days(90);
/// How long the counts of a scan are kept.
pub const SCANS_KEPT: Duration = Duration::days(365);

/// From the least to the most serious.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    pub const ALL: [Severity; 5] = [
        Severity::Info,
        Severity::Low,
        Severity::Medium,
        Severity::High,
        Severity::Critical,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Low => "low",
            Severity::Medium => "medium",
            Severity::High => "high",
            Severity::Critical => "critical",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        Self::ALL
            .into_iter()
            .find(|severity| severity.as_str() == value)
            .ok_or_else(|| {
                DomainError::Validation(format!(
                    "unknown severity '{value}': use info, low, medium, high or critical"
                ))
            })
    }
}

/// What a finding breaks, as the analysis described it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub title: String,
    /// Markdown, from whoever wrote the report.
    pub help: String,
    pub url: Option<String>,
}

/// Lines of a file, from 1, the last one included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lines {
    pub first: i32,
    pub last: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Recognises it from one scan to the next.
    pub fingerprint: String,
    pub rule: Arc<Rule>,
    pub severity: Severity,
    pub message: String,
    /// Relative to the repository, with `/`.
    pub path: String,
    /// `None` for the file as a whole.
    pub lines: Option<Lines>,
}

/// What one analyser found in a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysis {
    /// Names the analyser, the same from one scan to the next.
    pub source: String,
    pub findings: Vec<Finding>,
    /// Why the findings may not be all there. Without it, a finding of the previous scan that isn't here is gone.
    pub problem: Option<String>,
}

/// What a scanned commit is compared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanTarget {
    /// With the branch's own baseline, which it then becomes.
    Branch(String),
    /// With the baseline of the target branch, which stays as it is.
    MergeRequest { id: Uuid, target_branch: String },
    /// With nothing: a tag.
    Nothing,
}

/// Where a report of analyses comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedCommit {
    pub repository_id: Uuid,
    pub pipeline_id: Uuid,
    pub job_id: Uuid,
    /// The name of the report. Two jobs that analyse two parts of a repository give theirs a name each.
    pub name: String,
    pub target: ScanTarget,
    pub commit_sha: String,
    /// When the first pipeline of this commit started.
    pub commit_at: DateTime<Utc>,
    pub pipeline_at: DateTime<Utc>,
}

/// An analysis of a commit, once recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    pub id: Uuid,
    pub job_id: Uuid,
    pub source: String,
    pub name: String,
    pub commit_sha: String,
    pub problem: Option<String>,
    pub total: i32,
    /// `None` when there was no baseline to compare with.
    pub new_count: Option<i32>,
    /// Those of the baseline that are gone. `None` too when the scan may have missed some.
    pub closed_count: Option<i32>,
    pub created_at: DateTime<Utc>,
}

/// Where an analyser stands on a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Baseline {
    pub source: String,
    pub name: String,
    pub commit_sha: String,
    pub problem: Option<String>,
    pub scanned_at: DateTime<Utc>,
    pub open_count: i64,
}

/// A finding of a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchFinding {
    pub id: Uuid,
    pub source: String,
    pub name: String,
    pub finding: Finding,
    pub first_seen_at: DateTime<Utc>,
    /// Later than `first_seen_at` for one that was closed and came back.
    pub opened_at: DateTime<Utc>,
    pub opened_commit: String,
    pub closed_at: Option<DateTime<Utc>>,
    pub closed_commit: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindingFilter {
    pub closed: bool,
    pub source: Option<String>,
    pub severity: Option<Severity>,
}

#[async_trait]
pub trait FindingStorePort: Send + Sync {
    /// Records the analyses of a report, in place of those the job sent earlier under the same name, and brings the
    /// baseline of its branch up to date: what is gone is closed, what comes back is reopened. A commit older than the one
    /// the baseline is at leaves it alone.
    async fn record(
        &self,
        commit: &ScannedCommit,
        analyses: &[Analysis],
        now: DateTime<Utc>,
    ) -> Result<(), DomainError>;
    async fn list_for_pipeline(&self, pipeline_id: Uuid) -> Result<Vec<Scan>, DomainError>;
    /// The last scan of each analyser, with the findings the merge request brings. All those of the scan when there was no
    /// baseline to compare with.
    async fn list_for_merge_request(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<(Scan, Vec<Finding>)>, DomainError>;
    async fn baselines(
        &self,
        repository_id: Uuid,
        branch: &str,
    ) -> Result<Vec<Baseline>, DomainError>;
    /// The most serious first.
    async fn list_for_branch(
        &self,
        repository_id: Uuid,
        branch: &str,
        filter: &FindingFilter,
        page: Page,
    ) -> Result<Vec<BranchFinding>, DomainError>;
    /// Deletes what is past its time. Returns how many findings and scans that was.
    async fn sweep(&self, now: DateTime<Utc>) -> Result<u64, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severities_are_ordered_and_read_back() {
        assert!(Severity::ALL.is_sorted());
        for severity in Severity::ALL {
            assert_eq!(Severity::parse(severity.as_str()).unwrap(), severity);
        }
        assert!(Severity::parse("High").is_err());
    }
}
