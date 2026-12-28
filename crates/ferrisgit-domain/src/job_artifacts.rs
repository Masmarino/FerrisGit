//! What a job keeps once it ends: the files its `artifacts` name, in one `.tar.gz` stored with the job.

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::DomainError;

/// The most paths one job's `artifacts` may name.
pub const MAX_ARTIFACT_PATHS: usize = 50;
pub const MAX_ARTIFACT_PATH_CHARS: usize = 500;
/// How long artifacts stay when the job says nothing.
pub const DEFAULT_ARTIFACT_EXPIRY_DAYS: i64 = 30;
pub const MAX_ARTIFACT_EXPIRY_DAYS: i64 = 365;
/// The archive a job may upload, unless an administrator says otherwise.
pub const DEFAULT_MAX_ARTIFACT_SIZE_MB: i32 = 100;
pub const MAX_ARTIFACT_SIZE_MB_LIMIT: i32 = 10_240;

/// When a job uploads its artifacts, from how it ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactsWhen {
    #[default]
    OnSuccess,
    OnFailure,
    Always,
}

impl ArtifactsWhen {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OnSuccess => "on_success",
            Self::OnFailure => "on_failure",
            Self::Always => "always",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "on_success" => Ok(Self::OnSuccess),
            "on_failure" => Ok(Self::OnFailure),
            "always" => Ok(Self::Always),
            other => Err(DomainError::Infrastructure(format!(
                "unknown artifacts when '{other}'"
            ))),
        }
    }

    /// Whether a job that ended this way uploads.
    pub fn applies(&self, succeeded: bool) -> bool {
        match self {
            Self::OnSuccess => succeeded,
            Self::OnFailure => !succeeded,
            Self::Always => true,
        }
    }
}

fn is_on_success(when: &ArtifactsWhen) -> bool {
    *when == ArtifactsWhen::OnSuccess
}

/// `artifacts:` as the pipeline file writes it.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArtifactsDefinition {
    pub paths: Vec<String>,
    /// `30 days`, `1 week`, `12 hours`… Left out, 30 days.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expire_in: Option<String>,
    #[serde(default, skip_serializing_if = "is_on_success")]
    pub when: ArtifactsWhen,
}

impl ArtifactsDefinition {
    /// Why this `artifacts` can't be kept, if it can't.
    pub fn check(&self) -> Result<(), String> {
        if self.paths.is_empty() {
            return Err("`paths` names no file".to_string());
        }
        if self.paths.len() > MAX_ARTIFACT_PATHS {
            return Err(format!("`paths` names at most {MAX_ARTIFACT_PATHS} paths"));
        }
        for path in &self.paths {
            check_artifact_path(path)?;
        }
        if let Some(expire_in) = &self.expire_in {
            parse_expire_in(expire_in)?;
        }
        Ok(())
    }

    /// What the job keeps of it. Call `check` first: an expiry it can't read falls back to the default.
    pub fn spec(&self) -> JobArtifactsSpec {
        let expire_in = self
            .expire_in
            .as_deref()
            .and_then(|text| parse_expire_in(text).ok())
            .unwrap_or_else(|| Duration::days(DEFAULT_ARTIFACT_EXPIRY_DAYS));
        JobArtifactsSpec {
            paths: self.paths.clone(),
            when: self.when,
            expire_in_seconds: expire_in.num_seconds(),
        }
    }
}

/// A path of `artifacts.paths`: relative to the job's folder, in `/`-separated segments where `*` stands for any run of
/// characters and `?` for one, as the shell reads them. A path that names a folder takes all it holds.
pub fn check_artifact_path(path: &str) -> Result<(), String> {
    let invalid = |reason: &str| Err(format!("invalid artifacts path '{path}': {reason}"));
    if path.is_empty() {
        return invalid("it is empty");
    }
    if path.chars().count() > MAX_ARTIFACT_PATH_CHARS {
        return invalid(&format!(
            "it is longer than {MAX_ARTIFACT_PATH_CHARS} characters"
        ));
    }
    if path.chars().any(char::is_control) {
        return invalid("it holds a control character");
    }
    if path.starts_with('/') || path.starts_with('~') {
        return invalid("it must be relative to the job's folder");
    }
    if path.starts_with('-') {
        return invalid("it can't start with -");
    }
    if path.contains(['\\', '[', ']', '{', '}', '$', '`']) {
        return invalid("only * and ? are wildcards, and \\ [ ] { } $ ` are not allowed");
    }
    let segments = path.strip_suffix('/').unwrap_or(path);
    for segment in segments.split('/') {
        match segment {
            "" => return invalid("it has an empty segment (//)"),
            "." | ".." => return invalid("it can't use . or .."),
            _ => {}
        }
    }
    Ok(())
}

/// `30 days`, `1 week`, `12 hours`, `45 minutes`, or the short `30d`, `1w`, `12h`, `45m`. From 1 minute to 365 days.
pub fn parse_expire_in(text: &str) -> Result<Duration, String> {
    let invalid = || {
        Err(format!(
            "invalid artifacts expire_in '{text}': write a number and minutes, hours, days or weeks, like '30 days'"
        ))
    };
    let trimmed = text.trim();
    let digits: String = trimmed.chars().take_while(char::is_ascii_digit).collect();
    let unit = trimmed[digits.len()..].trim().to_ascii_lowercase();
    let Ok(count) = digits.parse::<i64>() else {
        return invalid();
    };
    let per_unit = match unit.as_str() {
        "m" | "min" | "mins" | "minute" | "minutes" => 60,
        "h" | "hour" | "hours" => 3_600,
        "d" | "day" | "days" => 86_400,
        "w" | "week" | "weeks" => 604_800,
        _ => return invalid(),
    };
    let Some(seconds) = count.checked_mul(per_unit) else {
        return invalid();
    };
    if !(60..=MAX_ARTIFACT_EXPIRY_DAYS * 86_400).contains(&seconds) {
        return Err(format!(
            "invalid artifacts expire_in '{text}': it goes from 1 minute to {MAX_ARTIFACT_EXPIRY_DAYS} days"
        ));
    }
    Ok(Duration::seconds(seconds))
}

/// What a job keeps of its file's `artifacts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobArtifactsSpec {
    pub paths: Vec<String>,
    pub when: ArtifactsWhen,
    pub expire_in_seconds: i64,
}

/// A job's uploaded archive.
#[derive(Debug, Clone, PartialEq)]
pub struct JobArtifact {
    pub job_id: Uuid,
    pub repository_id: Uuid,
    /// Relative to `STORAGE_ROOT`.
    pub disk_path: String,
    pub size_bytes: i64,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[async_trait]
pub trait JobArtifactStorePort: Send + Sync {
    /// Keeps `artifact`, in place of the job's earlier one if it uploaded twice.
    async fn save(&self, artifact: &JobArtifact) -> Result<(), DomainError>;
    async fn find(&self, job_id: Uuid) -> Result<Option<JobArtifact>, DomainError>;
    async fn list_for_jobs(&self, job_ids: &[Uuid]) -> Result<Vec<JobArtifact>, DomainError>;
    /// Forgets at most `limit` artifacts expired at `now`, and returns them so their files can go.
    async fn take_expired(
        &self,
        now: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<JobArtifact>, DomainError>;
}

/// Where the archives live on disk, beside the rows of `JobArtifactStorePort`.
#[async_trait]
pub trait JobArtifactStoragePort: Send + Sync {
    /// The `disk_path` of a job's archive. No I/O.
    fn disk_path(&self, repository_id: Uuid, job_id: Uuid) -> String;
    /// Maps a stored `disk_path` to a filesystem path. No I/O.
    fn absolute_path(&self, disk_path: &str) -> std::path::PathBuf;
    async fn delete(&self, disk_path: &str) -> Result<(), DomainError>;
    /// Best-effort cleanup for a deleted repository: everything is under its id.
    async fn delete_all_for_repository(&self, repository_id: Uuid) -> Result<(), DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_relative_and_uses_only_star_and_question_mark() {
        for good in [
            "dist/",
            "target/release/app",
            "*.log",
            "reports/??.xml",
            ".coverage",
        ] {
            assert!(check_artifact_path(good).is_ok(), "{good}");
        }
        for (bad, why) in [
            ("", "empty"),
            ("/etc/passwd", "relative"),
            ("~/x", "relative"),
            ("../secret", ". or .."),
            ("a/../../b", ". or .."),
            ("./dist", ". or .."),
            ("a//b", "empty segment"),
            ("-rf", "start with -"),
            ("out/{a,b}", "wildcards"),
            ("$(id)", "wildcards"),
            ("a\nb", "control"),
        ] {
            let error = check_artifact_path(bad).unwrap_err();
            assert!(error.contains(why), "{bad}: {error}");
        }
    }

    #[test]
    fn an_expiry_reads_a_number_and_a_unit() {
        assert_eq!(parse_expire_in("30 days"), Ok(Duration::days(30)));
        assert_eq!(parse_expire_in("1 week"), Ok(Duration::weeks(1)));
        assert_eq!(parse_expire_in("12h"), Ok(Duration::hours(12)));
        assert_eq!(parse_expire_in(" 45 Minutes "), Ok(Duration::minutes(45)));
        for bad in [
            "",
            "soon",
            "30",
            "1 year",
            "0 days",
            "366 days",
            "99999999999999999 weeks",
        ] {
            assert!(parse_expire_in(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_definition_keeps_its_paths_and_defaults_to_30_days_on_success() {
        let definition = ArtifactsDefinition {
            paths: vec!["dist/".to_string()],
            expire_in: None,
            when: ArtifactsWhen::default(),
        };
        assert_eq!(definition.check(), Ok(()));
        assert_eq!(
            definition.spec(),
            JobArtifactsSpec {
                paths: vec!["dist/".to_string()],
                when: ArtifactsWhen::OnSuccess,
                expire_in_seconds: 30 * 86_400,
            }
        );
        let empty = ArtifactsDefinition {
            paths: vec![],
            ..definition
        };
        assert!(empty.check().unwrap_err().contains("names no file"));
    }

    #[test]
    fn when_says_which_endings_upload() {
        assert!(ArtifactsWhen::OnSuccess.applies(true));
        assert!(!ArtifactsWhen::OnSuccess.applies(false));
        assert!(ArtifactsWhen::OnFailure.applies(false));
        assert!(!ArtifactsWhen::OnFailure.applies(true));
        assert!(ArtifactsWhen::Always.applies(true) && ArtifactsWhen::Always.applies(false));
        for when in [
            ArtifactsWhen::OnSuccess,
            ArtifactsWhen::OnFailure,
            ArtifactsWhen::Always,
        ] {
            assert_eq!(ArtifactsWhen::parse(when.as_str()).unwrap(), when);
        }
    }
}
