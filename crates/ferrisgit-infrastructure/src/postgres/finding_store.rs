use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::finding::{
    Analysis, BASELINE_KEPT, Baseline, BranchFinding, CLOSED_KEPT, Finding, FindingFilter,
    FindingStorePort, Lines, MAX_KEPT, MERGED_KEPT, Rule, SCANS_KEPT, Scan, ScanTarget,
    ScannedCommit, Severity,
};
use ferrisgit_domain::text_limits::{PAGE_SIZE, Page};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::error::infra;

pub struct PostgresFindingStore {
    pool: PgPool,
}

impl PostgresFindingStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// The columns of a scan, in every query that reads one. A macro, so that queries stay static strings.
macro_rules! scan_columns {
    () => {
        "id, job_id, source, name, commit_sha, problem, total, new_count, closed_count, created_at"
    };
}

#[derive(sqlx::FromRow)]
struct ScanRow {
    id: Uuid,
    job_id: Uuid,
    source: String,
    name: String,
    commit_sha: String,
    problem: Option<String>,
    total: i32,
    new_count: Option<i32>,
    closed_count: Option<i32>,
    created_at: DateTime<Utc>,
}

impl From<ScanRow> for Scan {
    fn from(row: ScanRow) -> Self {
        Self {
            id: row.id,
            job_id: row.job_id,
            source: row.source,
            name: row.name,
            commit_sha: row.commit_sha,
            problem: row.problem,
            total: row.total,
            new_count: row.new_count,
            closed_count: row.closed_count,
            created_at: row.created_at,
        }
    }
}

/// The columns of a finding `f` and of its rule `r`.
macro_rules! finding_columns {
    () => {
        "f.fingerprint, f.severity, f.message, f.path, f.first_line, f.last_line, r.rule_id, r.title, r.help, r.url"
    };
}

/// The most serious first, then by place.
macro_rules! finding_order {
    () => {
        "array_position(ARRAY['critical', 'high', 'medium', 'low', 'info'], f.severity), \
         f.path, f.first_line NULLS FIRST, f.fingerprint"
    };
}

#[derive(sqlx::FromRow)]
struct FindingRow {
    fingerprint: String,
    severity: String,
    message: String,
    path: String,
    first_line: Option<i32>,
    last_line: Option<i32>,
    rule_id: String,
    title: String,
    help: String,
    url: Option<String>,
}

impl TryFrom<FindingRow> for Finding {
    type Error = DomainError;

    fn try_from(row: FindingRow) -> Result<Self, DomainError> {
        Ok(Self {
            fingerprint: row.fingerprint,
            rule: Arc::new(Rule {
                id: row.rule_id,
                title: row.title,
                help: row.help,
                url: row.url,
            }),
            severity: Severity::parse(&row.severity)?,
            message: row.message,
            path: row.path,
            lines: row
                .first_line
                .zip(row.last_line)
                .map(|(first, last)| Lines { first, last }),
        })
    }
}

#[derive(sqlx::FromRow)]
struct BranchFindingRow {
    id: Uuid,
    source: String,
    name: String,
    #[sqlx(flatten)]
    finding: FindingRow,
    first_seen_at: DateTime<Utc>,
    opened_at: DateTime<Utc>,
    opened_commit: String,
    closed_at: Option<DateTime<Utc>>,
    closed_commit: Option<String>,
}

/// The findings of an analysis, a column each, as `unnest` takes them.
#[derive(Default)]
struct Columns<'a> {
    fingerprints: Vec<&'a str>,
    rules: Vec<i64>,
    severities: Vec<&'a str>,
    messages: Vec<&'a str>,
    paths: Vec<&'a str>,
    first_lines: Vec<Option<i32>>,
    last_lines: Vec<Option<i32>>,
}

impl<'a> Columns<'a> {
    fn new(findings: &[&'a Finding], rules: &HashMap<usize, i64>) -> Self {
        let mut columns = Self::default();
        for finding in findings {
            columns.fingerprints.push(&finding.fingerprint);
            columns.rules.push(rules[&address(&finding.rule)]);
            columns.severities.push(finding.severity.as_str());
            columns.messages.push(&finding.message);
            columns.paths.push(&finding.path);
            columns.first_lines.push(finding.lines.map(|l| l.first));
            columns.last_lines.push(finding.lines.map(|l| l.last));
        }
        columns
    }
}

/// The findings of a rule share it: where it is tells it from the others while a scan is recorded.
fn address(rule: &Arc<Rule>) -> usize {
    Arc::as_ptr(rule) as usize
}

/// What tells one wording of a rule from another.
fn digest(rule: &Rule) -> String {
    let mut hasher = Sha256::new();
    let url = rule.url.as_deref().unwrap_or_default();
    for part in [&rule.id, &rule.title, &rule.help, url] {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    hex::encode(hasher.finalize())
}

/// The id of each rule, by `address`. They are written in the order of their digests, so that two scans at once wait for
/// each other instead of blocking each other.
async fn save_rules(
    db: &mut PgConnection,
    repository_id: Uuid,
    findings: &[&Finding],
) -> Result<HashMap<usize, i64>, DomainError> {
    let by_address: HashMap<usize, &Rule> = findings
        .iter()
        .map(|finding| (address(&finding.rule), &*finding.rule))
        .collect();
    let digest_of: HashMap<usize, String> = by_address
        .iter()
        .map(|(address, rule)| (*address, digest(rule)))
        .collect();
    let rules: BTreeMap<&str, &Rule> = digest_of
        .iter()
        .map(|(address, digest)| (digest.as_str(), by_address[address]))
        .collect();
    let digests: Vec<&str> = rules.keys().copied().collect();
    let ids: Vec<&str> = rules.values().map(|rule| rule.id.as_str()).collect();
    let titles: Vec<&str> = rules.values().map(|rule| rule.title.as_str()).collect();
    let helps: Vec<&str> = rules.values().map(|rule| rule.help.as_str()).collect();
    let urls: Vec<Option<&str>> = rules.values().map(|rule| rule.url.as_deref()).collect();
    // The update changes nothing: it returns the id of a rule that was there, and holds it until the scan is recorded.
    let saved: Vec<(String, i64)> = sqlx::query_as(
        "INSERT INTO finding_rules (repository_id, digest, rule_id, title, help, url) \
         SELECT $1, * FROM unnest($2::text[], $3::text[], $4::text[], $5::text[], $6::text[]) \
         ON CONFLICT (repository_id, digest) DO UPDATE SET digest = EXCLUDED.digest \
         RETURNING digest, id",
    )
    .bind(repository_id)
    .bind(digests)
    .bind(ids)
    .bind(titles)
    .bind(helps)
    .bind(urls)
    .fetch_all(db)
    .await
    .map_err(infra)?;
    let saved: HashMap<String, i64> = saved.into_iter().collect();
    Ok(digest_of
        .into_iter()
        .map(|(address, digest)| (address, saved[&digest]))
        .collect())
}

/// What comparing a scan gave.
#[derive(Default)]
struct Compared {
    new_count: Option<i32>,
    closed_count: Option<i32>,
}

#[derive(sqlx::FromRow)]
struct BaselineState {
    id: Uuid,
    first_pipeline_id: Uuid,
    commit_sha: String,
    commit_at: DateTime<Utc>,
}

/// Brings the baseline of `branch` to the scanned commit.
async fn update_baseline(
    db: &mut PgConnection,
    commit: &ScannedCommit,
    branch: &str,
    analysis: &Analysis,
    now: DateTime<Utc>,
) -> Result<Compared, DomainError> {
    // The row is locked until the end: two scans of a branch are recorded one after the other.
    let baseline: BaselineState = sqlx::query_as(
        "INSERT INTO finding_baselines \
             (repository_id, branch, source, name, first_pipeline_id, commit_sha, commit_at, problem, scanned_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         ON CONFLICT (repository_id, branch, source, name) DO UPDATE SET branch = EXCLUDED.branch \
         RETURNING id, first_pipeline_id, commit_sha, commit_at",
    )
    .bind(commit.repository_id)
    .bind(branch)
    .bind(&analysis.source)
    .bind(&commit.name)
    .bind(commit.pipeline_id)
    .bind(&commit.commit_sha)
    .bind(commit.commit_at)
    .bind(&analysis.problem)
    .bind(now)
    .fetch_one(&mut *db)
    .await
    .map_err(infra)?;
    if commit.commit_at < baseline.commit_at && commit.commit_sha != baseline.commit_sha {
        return Ok(Compared::default());
    }

    let findings: Vec<&Finding> = analysis.findings.iter().collect();
    let rules = save_rules(db, commit.repository_id, &findings).await?;
    let columns = Columns::new(&findings, &rules);
    // One that this same pipeline closed, before its report was sent again, was never gone.
    sqlx::query(
        "INSERT INTO findings (baseline_id, fingerprint, rule_ref, severity, message, path, first_line, last_line, \
             first_seen_at, last_seen_at, opened_at, opened_commit, opened_pipeline_id) \
         SELECT $1, *, $9, $9, $9, $10, $11 FROM unnest( \
             $2::text[], $3::bigint[], $4::text[], $5::text[], $6::text[], $7::integer[], $8::integer[]) \
         ON CONFLICT (baseline_id, fingerprint) DO UPDATE SET \
             rule_ref = EXCLUDED.rule_ref, severity = EXCLUDED.severity, message = EXCLUDED.message, \
             path = EXCLUDED.path, first_line = EXCLUDED.first_line, last_line = EXCLUDED.last_line, \
             last_seen_at = EXCLUDED.last_seen_at, \
             opened_at = CASE WHEN findings.closed_pipeline_id <> $11 THEN $9 ELSE findings.opened_at END, \
             opened_commit = CASE WHEN findings.closed_pipeline_id <> $11 THEN $10 ELSE findings.opened_commit END, \
             opened_pipeline_id = \
                 CASE WHEN findings.closed_pipeline_id <> $11 THEN $11 ELSE findings.opened_pipeline_id END, \
             closed_at = NULL, closed_commit = NULL, closed_pipeline_id = NULL",
    )
    .bind(baseline.id)
    .bind(&columns.fingerprints)
    .bind(&columns.rules)
    .bind(&columns.severities)
    .bind(&columns.messages)
    .bind(&columns.paths)
    .bind(&columns.first_lines)
    .bind(&columns.last_lines)
    .bind(now)
    .bind(&commit.commit_sha)
    .bind(commit.pipeline_id)
    .execute(&mut *db)
    .await
    .map_err(infra)?;

    if analysis.problem.is_none() {
        // What only an earlier version of this same report had never was in the branch.
        sqlx::query(
            "DELETE FROM findings WHERE baseline_id = $1 AND closed_at IS NULL AND opened_pipeline_id = $2 \
                 AND first_seen_at = opened_at AND fingerprint NOT IN (SELECT unnest($3::text[]))",
        )
        .bind(baseline.id)
        .bind(commit.pipeline_id)
        .bind(&columns.fingerprints)
        .execute(&mut *db)
        .await
        .map_err(infra)?;
        sqlx::query(
            "UPDATE findings SET closed_at = $2, closed_commit = $3, closed_pipeline_id = $4 \
             WHERE baseline_id = $1 AND closed_at IS NULL AND fingerprint NOT IN (SELECT unnest($5::text[]))",
        )
        .bind(baseline.id)
        .bind(now)
        .bind(&commit.commit_sha)
        .bind(commit.pipeline_id)
        .bind(&columns.fingerprints)
        .execute(&mut *db)
        .await
        .map_err(infra)?;
    }
    // A scan that never ends well closes nothing: what it hasn't seen for the longest time makes room.
    sqlx::query(
        "DELETE FROM findings WHERE id IN (SELECT id FROM findings WHERE baseline_id = $1 \
             ORDER BY closed_at IS NOT NULL, COALESCE(closed_at, last_seen_at) DESC, id OFFSET $2)",
    )
    .bind(baseline.id)
    .bind(MAX_KEPT)
    .execute(&mut *db)
    .await
    .map_err(infra)?;
    sqlx::query(
        "UPDATE finding_baselines SET commit_sha = $2, commit_at = GREATEST(commit_at, $3), problem = $4, \
             scanned_at = $5 WHERE id = $1",
    )
    .bind(baseline.id)
    .bind(&commit.commit_sha)
    .bind(commit.commit_at)
    .bind(&analysis.problem)
    .bind(now)
    .execute(&mut *db)
    .await
    .map_err(infra)?;
    if baseline.first_pipeline_id == commit.pipeline_id {
        return Ok(Compared::default());
    }

    let (new_count, closed_count): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE closed_at IS NULL AND opened_pipeline_id = $2), \
             count(*) FILTER (WHERE closed_pipeline_id = $2 AND opened_pipeline_id <> $2) \
         FROM findings WHERE baseline_id = $1",
    )
    .bind(baseline.id)
    .bind(commit.pipeline_id)
    .fetch_one(db)
    .await
    .map_err(infra)?;
    Ok(Compared {
        new_count: Some(new_count as i32),
        closed_count: analysis.problem.is_none().then_some(closed_count as i32),
    })
}

/// Compares the scan of a merge request with the baseline of its target branch as it was when its pipeline started, and
/// returns the findings to keep: those the baseline doesn't have.
async fn compare_with_target<'a>(
    db: &mut PgConnection,
    commit: &ScannedCommit,
    target_branch: &str,
    analysis: &'a Analysis,
) -> Result<(Compared, Vec<&'a Finding>), DomainError> {
    let all: Vec<&Finding> = analysis.findings.iter().collect();
    let baseline: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM finding_baselines WHERE repository_id = $1 AND branch = $2 AND source = $3 AND name = $4",
    )
    .bind(commit.repository_id)
    .bind(target_branch)
    .bind(&analysis.source)
    .bind(&commit.name)
    .fetch_optional(&mut *db)
    .await
    .map_err(infra)?;
    let Some(baseline) = baseline else {
        return Ok((Compared::default(), all));
    };
    // What the target branch fixed since isn't new, and what it brought since isn't gone.
    let known: Vec<(String, bool)> = sqlx::query_as(
        "SELECT fingerprint, opened_at <= $2 FROM findings \
         WHERE baseline_id = $1 AND (closed_at IS NULL OR closed_at > $2)",
    )
    .bind(baseline)
    .bind(commit.pipeline_at)
    .fetch_all(db)
    .await
    .map_err(infra)?;
    let known: HashMap<String, bool> = known.into_iter().collect();
    let new: Vec<&Finding> = all
        .iter()
        .copied()
        .filter(|finding| !known.contains_key(&finding.fingerprint))
        .collect();
    let found: HashSet<&str> = all
        .iter()
        .map(|finding| finding.fingerprint.as_str())
        .collect();
    let gone = known
        .iter()
        .filter(|(fingerprint, lasting)| **lasting && !found.contains(fingerprint.as_str()))
        .count();
    let compared = Compared {
        new_count: Some(new.len() as i32),
        closed_count: analysis.problem.is_none().then_some(gone as i32),
    };
    Ok((compared, new))
}

async fn save_scan(
    db: &mut PgConnection,
    commit: &ScannedCommit,
    analysis: &Analysis,
    compared: &Compared,
    now: DateTime<Utc>,
) -> Result<Uuid, DomainError> {
    let merge_request_id = match &commit.target {
        ScanTarget::MergeRequest { id, .. } => Some(*id),
        ScanTarget::Branch(_) | ScanTarget::Nothing => None,
    };
    sqlx::query_scalar(
        "INSERT INTO scans (repository_id, pipeline_id, job_id, merge_request_id, source, name, commit_sha, commit_at, \
             problem, total, new_count, closed_count, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) RETURNING id",
    )
    .bind(commit.repository_id)
    .bind(commit.pipeline_id)
    .bind(commit.job_id)
    .bind(merge_request_id)
    .bind(&analysis.source)
    .bind(&commit.name)
    .bind(&commit.commit_sha)
    .bind(commit.commit_at)
    .bind(&analysis.problem)
    .bind(analysis.findings.len() as i32)
    .bind(compared.new_count)
    .bind(compared.closed_count)
    .bind(now)
    .fetch_one(db)
    .await
    .map_err(infra)
}

/// Keeps the findings of the last scan of a merge request, and drops those of the scans before it.
async fn keep_last_findings(
    db: &mut PgConnection,
    commit: &ScannedCommit,
    merge_request_id: Uuid,
    scan_id: Uuid,
    source: &str,
    findings: &[&Finding],
) -> Result<(), DomainError> {
    let last: Uuid = sqlx::query_scalar(
        "SELECT id FROM scans WHERE merge_request_id = $1 AND source = $2 AND name = $3 \
         ORDER BY commit_at DESC, created_at DESC, id LIMIT 1",
    )
    .bind(merge_request_id)
    .bind(source)
    .bind(&commit.name)
    .fetch_one(&mut *db)
    .await
    .map_err(infra)?;
    if last != scan_id {
        return Ok(());
    }
    sqlx::query(
        "DELETE FROM scan_findings f USING scans s WHERE s.id = f.scan_id AND s.merge_request_id = $1 \
             AND s.source = $2 AND s.name = $3",
    )
    .bind(merge_request_id)
    .bind(source)
    .bind(&commit.name)
    .execute(&mut *db)
    .await
    .map_err(infra)?;
    let rules = save_rules(db, commit.repository_id, findings).await?;
    let columns = Columns::new(findings, &rules);
    sqlx::query(
        "INSERT INTO scan_findings (scan_id, fingerprint, rule_ref, severity, message, path, first_line, last_line) \
         SELECT $1, * FROM unnest( \
             $2::text[], $3::bigint[], $4::text[], $5::text[], $6::text[], $7::integer[], $8::integer[])",
    )
    .bind(scan_id)
    .bind(&columns.fingerprints)
    .bind(&columns.rules)
    .bind(&columns.severities)
    .bind(&columns.messages)
    .bind(&columns.paths)
    .bind(&columns.first_lines)
    .bind(&columns.last_lines)
    .execute(db)
    .await
    .map_err(infra)?;
    Ok(())
}

#[async_trait]
impl FindingStorePort for PostgresFindingStore {
    async fn record(
        &self,
        commit: &ScannedCommit,
        analyses: &[Analysis],
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(infra)?;
        if let ScanTarget::MergeRequest { id, .. } = &commit.target {
            // Two pipelines of a merge request are recorded one after the other.
            sqlx::query("SELECT 1 FROM merge_requests WHERE id = $1 FOR NO KEY UPDATE")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(infra)?;
        }
        sqlx::query("DELETE FROM scans WHERE job_id = $1 AND name = $2")
            .bind(commit.job_id)
            .bind(&commit.name)
            .execute(&mut *tx)
            .await
            .map_err(infra)?;
        for analysis in analyses {
            match &commit.target {
                ScanTarget::Branch(branch) => {
                    let compared = update_baseline(&mut tx, commit, branch, analysis, now).await?;
                    save_scan(&mut tx, commit, analysis, &compared, now).await?;
                }
                ScanTarget::MergeRequest { id, target_branch } => {
                    let (compared, findings) =
                        compare_with_target(&mut tx, commit, target_branch, analysis).await?;
                    let scan_id = save_scan(&mut tx, commit, analysis, &compared, now).await?;
                    let source = &analysis.source;
                    keep_last_findings(&mut tx, commit, *id, scan_id, source, &findings).await?;
                }
                ScanTarget::Nothing => {
                    save_scan(&mut tx, commit, analysis, &Compared::default(), now).await?;
                }
            }
        }
        tx.commit().await.map_err(infra)
    }

    async fn list_for_pipeline(&self, pipeline_id: Uuid) -> Result<Vec<Scan>, DomainError> {
        let rows: Vec<ScanRow> = sqlx::query_as(concat!(
            "SELECT ",
            scan_columns!(),
            " FROM scans WHERE pipeline_id = $1 ORDER BY source, name, created_at, id"
        ))
        .bind(pipeline_id)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        Ok(rows.into_iter().map(Scan::from).collect())
    }

    async fn list_for_merge_request(
        &self,
        merge_request_id: Uuid,
    ) -> Result<Vec<(Scan, Vec<Finding>)>, DomainError> {
        let scans: Vec<ScanRow> = sqlx::query_as(concat!(
            "SELECT DISTINCT ON (source, name) ",
            scan_columns!(),
            " FROM scans WHERE merge_request_id = $1 \
             ORDER BY source, name, commit_at DESC, created_at DESC, id"
        ))
        .bind(merge_request_id)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        let mut found = Vec::with_capacity(scans.len());
        for scan in scans {
            let rows: Vec<FindingRow> = sqlx::query_as(concat!(
                "SELECT ",
                finding_columns!(),
                " FROM scan_findings f JOIN finding_rules r ON r.id = f.rule_ref \
                 WHERE f.scan_id = $1 ORDER BY ",
                finding_order!()
            ))
            .bind(scan.id)
            .fetch_all(&self.pool)
            .await
            .map_err(infra)?;
            let findings = rows
                .into_iter()
                .map(Finding::try_from)
                .collect::<Result<_, _>>()?;
            found.push((scan.into(), findings));
        }
        Ok(found)
    }

    async fn baselines(
        &self,
        repository_id: Uuid,
        branch: &str,
    ) -> Result<Vec<Baseline>, DomainError> {
        #[derive(sqlx::FromRow)]
        struct Row {
            source: String,
            name: String,
            commit_sha: String,
            problem: Option<String>,
            scanned_at: DateTime<Utc>,
            open_count: i64,
        }
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT b.source, b.name, b.commit_sha, b.problem, b.scanned_at, \
                 (SELECT count(*) FROM findings f WHERE f.baseline_id = b.id AND f.closed_at IS NULL) AS open_count \
             FROM finding_baselines b WHERE b.repository_id = $1 AND b.branch = $2 ORDER BY b.source, b.name",
        )
        .bind(repository_id)
        .bind(branch)
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        Ok(rows
            .into_iter()
            .map(|row| Baseline {
                source: row.source,
                name: row.name,
                commit_sha: row.commit_sha,
                problem: row.problem,
                scanned_at: row.scanned_at,
                open_count: row.open_count,
            })
            .collect())
    }

    async fn list_for_branch(
        &self,
        repository_id: Uuid,
        branch: &str,
        filter: &FindingFilter,
        page: Page,
    ) -> Result<Vec<BranchFinding>, DomainError> {
        let rows: Vec<BranchFindingRow> = sqlx::query_as(concat!(
            "SELECT f.id, b.source, b.name, ",
            finding_columns!(),
            ", f.first_seen_at, f.opened_at, f.opened_commit, f.closed_at, f.closed_commit \
             FROM findings f JOIN finding_baselines b ON b.id = f.baseline_id \
                 JOIN finding_rules r ON r.id = f.rule_ref \
             WHERE b.repository_id = $1 AND b.branch = $2 AND (f.closed_at IS NOT NULL) = $3 \
                 AND ($4::text IS NULL OR b.source = $4) AND ($5::text IS NULL OR f.severity = $5) \
             ORDER BY ",
            finding_order!(),
            ", f.id LIMIT $6 OFFSET $7"
        ))
        .bind(repository_id)
        .bind(branch)
        .bind(filter.closed)
        .bind(&filter.source)
        .bind(filter.severity.map(Severity::as_str))
        .bind(PAGE_SIZE)
        .bind(page.offset())
        .fetch_all(&self.pool)
        .await
        .map_err(infra)?;
        rows.into_iter()
            .map(|row| {
                Ok(BranchFinding {
                    id: row.id,
                    source: row.source,
                    name: row.name,
                    finding: row.finding.try_into()?,
                    first_seen_at: row.first_seen_at,
                    opened_at: row.opened_at,
                    opened_commit: row.opened_commit,
                    closed_at: row.closed_at,
                    closed_commit: row.closed_commit,
                })
            })
            .collect()
    }

    async fn sweep(&self, now: DateTime<Utc>) -> Result<u64, DomainError> {
        let mut swept = 0;
        for (sql, before) in [
            (
                "DELETE FROM findings WHERE closed_at < $1",
                now - CLOSED_KEPT,
            ),
            ("DELETE FROM scans WHERE created_at < $1", now - SCANS_KEPT),
            (
                "DELETE FROM scan_findings f USING scans s, merge_requests m \
                 WHERE s.id = f.scan_id AND m.id = s.merge_request_id AND m.closed_at < $1",
                now - MERGED_KEPT,
            ),
        ] {
            let deleted = sqlx::query(sql)
                .bind(before)
                .execute(&self.pool)
                .await
                .map_err(infra)?;
            swept += deleted.rows_affected();
        }
        // Compared with the last scan of the repository, not with today: one nobody pushes to keeps its findings.
        sqlx::query(
            "DELETE FROM finding_baselines b USING \
                 (SELECT repository_id, max(scanned_at) AS at FROM finding_baselines GROUP BY repository_id) last \
             WHERE last.repository_id = b.repository_id AND b.scanned_at < last.at - make_interval(days => $1)",
        )
        .bind(BASELINE_KEPT.num_days() as i32)
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        sqlx::query(
            "DELETE FROM finding_rules r WHERE NOT EXISTS (SELECT 1 FROM findings WHERE rule_ref = r.id) \
                 AND NOT EXISTS (SELECT 1 FROM scan_findings WHERE rule_ref = r.id)",
        )
        .execute(&self.pool)
        .await
        .map_err(infra)?;
        Ok(swept)
    }
}
