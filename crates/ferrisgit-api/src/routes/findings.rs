//! What the analyses of the code found (#18), by pipeline, merge request and branch. Read by whoever can read the
//! repository, like the reports they come from.

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::finding::{Baseline, BranchFinding, Finding, FindingFilter, Scan, Severity};
use ferrisgit_domain::repository_collaborator::CollaboratorRole;
use ferrisgit_domain::text_limits::Page;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth_middleware::AuthUser;
use crate::authz::require_role_by_id;
use crate::error::ApiError;
use crate::openapi::{ApiRouter, get};
use crate::routes::closing_references::default_branch;
use crate::routes::merge_requests::find_accessible_merge_request;
use crate::routes::pipelines::find_accessible_pipeline;
use crate::state::AppState;

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ScanResponse {
    id: Uuid,
    job_id: Uuid,
    /// What analysed, such as `ferrisgit-scan/conflict-markers`.
    source: String,
    /// The name of the report it was in.
    report_name: String,
    commit_sha: String,
    /// Why the findings may not be all there. `null` when they are.
    problem: Option<String>,
    total: i32,
    /// Those that weren't there before. `null` when there was nothing to compare with.
    new_count: Option<i32>,
    /// Those that are gone. `null` too when the findings may not be all there.
    closed_count: Option<i32>,
    created_at: DateTime<Utc>,
}

impl From<Scan> for ScanResponse {
    fn from(scan: Scan) -> Self {
        Self {
            id: scan.id,
            job_id: scan.job_id,
            source: scan.source,
            report_name: scan.name,
            commit_sha: scan.commit_sha,
            problem: scan.problem,
            total: scan.total,
            new_count: scan.new_count,
            closed_count: scan.closed_count,
            created_at: scan.created_at,
        }
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct RuleResponse {
    id: String,
    title: String,
    /// Markdown, written by the analysis: to be displayed as such, never as HTML.
    help: String,
    url: Option<String>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct FindingResponse {
    /// Recognises the finding from one scan to the next.
    fingerprint: String,
    rule: RuleResponse,
    severity: Severity,
    message: String,
    path: String,
    /// From 1. `null` for the file as a whole.
    first_line: Option<i32>,
    last_line: Option<i32>,
}

impl From<Finding> for FindingResponse {
    fn from(finding: Finding) -> Self {
        let rule = RuleResponse {
            id: finding.rule.id.clone(),
            title: finding.rule.title.clone(),
            help: finding.rule.help.clone(),
            url: finding.rule.url.clone(),
        };
        Self {
            fingerprint: finding.fingerprint,
            rule,
            severity: finding.severity,
            message: finding.message,
            path: finding.path,
            first_line: finding.lines.map(|lines| lines.first),
            last_line: finding.lines.map(|lines| lines.last),
        }
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct MergeRequestScanResponse {
    #[serde(flatten)]
    scan: ScanResponse,
    /// What the merge request brings. Everything the scan found when `newCount` is `null`.
    findings: Vec<FindingResponse>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct BaselineResponse {
    source: String,
    report_name: String,
    /// The last commit analysed.
    commit_sha: String,
    problem: Option<String>,
    scanned_at: DateTime<Utc>,
    open_count: i64,
}

impl From<Baseline> for BaselineResponse {
    fn from(baseline: Baseline) -> Self {
        Self {
            source: baseline.source,
            report_name: baseline.name,
            commit_sha: baseline.commit_sha,
            problem: baseline.problem,
            scanned_at: baseline.scanned_at,
            open_count: baseline.open_count,
        }
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct BranchFindingResponse {
    id: Uuid,
    source: String,
    report_name: String,
    #[serde(flatten)]
    finding: FindingResponse,
    first_seen_at: DateTime<Utc>,
    /// Later than `firstSeenAt` for one that was closed and came back.
    opened_at: DateTime<Utc>,
    opened_commit: String,
    closed_at: Option<DateTime<Utc>>,
    closed_commit: Option<String>,
}

impl From<BranchFinding> for BranchFindingResponse {
    fn from(found: BranchFinding) -> Self {
        Self {
            id: found.id,
            source: found.source,
            report_name: found.name,
            finding: found.finding.into(),
            first_seen_at: found.first_seen_at,
            opened_at: found.opened_at,
            opened_commit: found.opened_commit,
            closed_at: found.closed_at,
            closed_commit: found.closed_commit,
        }
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct BranchFindingsResponse {
    /// `null` in an empty repository.
    branch: Option<String>,
    /// Where each analyser stands on the branch.
    baselines: Vec<BaselineResponse>,
    findings: Vec<BranchFindingResponse>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct FindingsQuery {
    /// The default branch without it.
    branch: Option<String>,
    /// `open`, the default, or `closed`.
    status: Option<String>,
    /// `info`, `low`, `medium`, `high` or `critical`.
    severity: Option<String>,
    source: Option<String>,
    /// From 1. A page has 500 entries, the last one fewer.
    page: Option<u32>,
}

impl FindingsQuery {
    fn filter(&self) -> Result<FindingFilter, DomainError> {
        let closed = match self.status.as_deref() {
            None | Some("open") => false,
            Some("closed") => true,
            Some(other) => {
                return Err(DomainError::Validation(format!(
                    "unknown status '{other}': use open or closed"
                )));
            }
        };
        Ok(FindingFilter {
            closed,
            source: self.source.clone(),
            severity: self.severity.as_deref().map(Severity::parse).transpose()?,
        })
    }
}

async fn for_pipeline(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(pipeline_id): Path<Uuid>,
) -> Result<Json<Vec<ScanResponse>>, ApiError> {
    let (pipeline, _) =
        find_accessible_pipeline(&state, user_id, pipeline_id, CollaboratorRole::Reader).await?;
    let scans = state.findings.list_for_pipeline(pipeline.id).await?;
    Ok(Json(scans.into_iter().map(Into::into).collect()))
}

async fn for_merge_request(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(merge_request_id): Path<Uuid>,
) -> Result<Json<Vec<MergeRequestScanResponse>>, ApiError> {
    let (mr, _) =
        find_accessible_merge_request(&state, user_id, merge_request_id, CollaboratorRole::Reader)
            .await?;
    let scans = state.findings.list_for_merge_request(mr.id).await?;
    Ok(Json(
        scans
            .into_iter()
            .map(|(scan, findings)| MergeRequestScanResponse {
                scan: scan.into(),
                findings: findings.into_iter().map(Into::into).collect(),
            })
            .collect(),
    ))
}

async fn for_branch(
    AuthUser(user_id): AuthUser,
    State(state): State<AppState>,
    Path(repository_id): Path<Uuid>,
    Query(query): Query<FindingsQuery>,
) -> Result<Json<BranchFindingsResponse>, ApiError> {
    let repo = require_role_by_id(&state, user_id, repository_id, CollaboratorRole::Reader).await?;
    let filter = query.filter()?;
    let branch = match query.branch {
        Some(branch) => Some(branch),
        None => default_branch(&state, &repo).await?.map(|b| b.name),
    };
    let Some(name) = &branch else {
        return Ok(Json(BranchFindingsResponse {
            branch,
            baselines: Vec::new(),
            findings: Vec::new(),
        }));
    };
    let baselines = state.findings.baselines(repo.id, name).await?;
    let findings = state
        .findings
        .list_for_branch(repo.id, name, &filter, Page::number(query.page))
        .await?;
    Ok(Json(BranchFindingsResponse {
        branch,
        baselines: baselines.into_iter().map(Into::into).collect(),
        findings: findings.into_iter().map(Into::into).collect(),
    }))
}

pub fn router() -> ApiRouter {
    ApiRouter::new()
        .route(
            "/pipelines/{id}/scans",
            get(for_pipeline, "List the scans of a pipeline"),
        )
        .route(
            "/merge-requests/{id}/findings",
            get(
                for_merge_request,
                "List the findings a merge request brings",
            ),
        )
        .route(
            "/repositories/{repository_id}/findings",
            get(for_branch, "List the findings of a branch"),
        )
}
