//! Machine-readable reports a job attaches to its pipeline: SARIF, LCOV, Cobertura, CycloneDX and JUnit. They are checked
//! when they arrive, kept with the pipeline, and read later to build findings and coverage.

use schemars::JsonSchema;
use std::path::PathBuf;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::DomainError;

/// The largest report accepted: it is read whole to be checked.
pub const MAX_REPORT_BYTES: usize = 50 * 1024 * 1024;
/// How many reports one job may attach.
pub const MAX_REPORTS_PER_JOB: usize = 50;
const MAX_REPORT_NAME_CHARS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReportFormat {
    /// Static analysis findings (SARIF 2.1, JSON).
    Sarif,
    /// Line coverage (LCOV tracefile, text).
    Lcov,
    /// Coverage (Cobertura XML).
    Cobertura,
    /// A software bill of materials (CycloneDX, JSON or XML).
    Cyclonedx,
    /// Test results (JUnit XML).
    Junit,
}

impl ReportFormat {
    pub const ALL: [ReportFormat; 5] = [
        ReportFormat::Sarif,
        ReportFormat::Lcov,
        ReportFormat::Cobertura,
        ReportFormat::Cyclonedx,
        ReportFormat::Junit,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ReportFormat::Sarif => "sarif",
            ReportFormat::Lcov => "lcov",
            ReportFormat::Cobertura => "cobertura",
            ReportFormat::Cyclonedx => "cyclonedx",
            ReportFormat::Junit => "junit",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DomainError> {
        Self::ALL
            .into_iter()
            .find(|format| format.as_str() == value)
            .ok_or_else(|| {
                DomainError::Validation(format!(
                    "unknown report format '{value}': use sarif, lcov, cobertura, cyclonedx or junit"
                ))
            })
    }

    /// Its name in messages.
    pub fn label(self) -> &'static str {
        match self {
            ReportFormat::Sarif => "SARIF",
            ReportFormat::Lcov => "LCOV",
            ReportFormat::Cobertura => "Cobertura",
            ReportFormat::Cyclonedx => "CycloneDX",
            ReportFormat::Junit => "JUnit",
        }
    }
}

/// What a report's content is, once checked: the file extension and media type it is served with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportEncoding {
    Json,
    Xml,
    Text,
}

impl ReportEncoding {
    pub fn as_str(self) -> &'static str {
        match self {
            ReportEncoding::Json => "json",
            ReportEncoding::Xml => "xml",
            ReportEncoding::Text => "text",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "json" => Some(ReportEncoding::Json),
            "xml" => Some(ReportEncoding::Xml),
            "text" => Some(ReportEncoding::Text),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ReportEncoding::Json => "json",
            ReportEncoding::Xml => "xml",
            ReportEncoding::Text => "info",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            ReportEncoding::Json => "application/json",
            ReportEncoding::Xml => "application/xml",
            ReportEncoding::Text => "text/plain; charset=utf-8",
        }
    }
}

/// A report's name tells two of the same format apart, like `unit` and `e2e`: letters, digits, `.`, `_` and `-`.
pub fn check_report_name(name: &str) -> Result<(), DomainError> {
    let valid = !name.is_empty()
        && name.chars().count() <= MAX_REPORT_NAME_CHARS
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if valid {
        Ok(())
    } else {
        Err(DomainError::Validation(format!(
            "invalid report name '{name}': up to {MAX_REPORT_NAME_CHARS} letters, digits, '.', '_' and '-', not starting with '.'"
        )))
    }
}

/// Checks that `content` is a report of `format`, and says how it is encoded. It is read, never run nor expanded: an XML
/// report can't declare a DOCTYPE, so no entity of it is ever resolved by whoever reads it later.
pub fn check_report(format: ReportFormat, content: &[u8]) -> Result<ReportEncoding, DomainError> {
    let invalid = |reason: String| {
        DomainError::Validation(format!(
            "this is not a valid {} report: {reason}",
            format.label()
        ))
    };
    if content.is_empty() {
        return Err(invalid("it is empty".to_string()));
    }
    if content.len() > MAX_REPORT_BYTES {
        return Err(invalid(format!(
            "it is larger than {} MiB",
            MAX_REPORT_BYTES / (1024 * 1024)
        )));
    }
    let content = content.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(content);
    match format {
        ReportFormat::Sarif => {
            #[derive(Deserialize)]
            struct Sarif {
                #[serde(rename = "version")]
                _version: String,
                #[serde(rename = "runs")]
                _runs: Vec<IgnoredAny>,
            }
            json::<Sarif>(content, "a SARIF log has a `version` and a `runs` array")
                .map_err(invalid)?;
            Ok(ReportEncoding::Json)
        }
        ReportFormat::Lcov => {
            let text = std::str::from_utf8(content)
                .map_err(|_| invalid("it is not UTF-8 text".to_string()))?;
            let mut lines = text.lines().map(str::trim);
            if !lines.clone().any(|line| line.starts_with("SF:"))
                || !lines.any(|line| line == "end_of_record")
            {
                return Err(invalid(
                    "an LCOV tracefile has `SF:` lines and ends its records with `end_of_record`"
                        .to_string(),
                ));
            }
            Ok(ReportEncoding::Text)
        }
        ReportFormat::Cobertura => {
            xml_root(content, &["coverage"]).map_err(invalid)?;
            Ok(ReportEncoding::Xml)
        }
        ReportFormat::Junit => {
            xml_root(content, &["testsuites", "testsuite"]).map_err(invalid)?;
            Ok(ReportEncoding::Xml)
        }
        ReportFormat::Cyclonedx => {
            let first = content
                .iter()
                .find(|byte| !byte.is_ascii_whitespace())
                .copied();
            if first == Some(b'{') {
                #[derive(Deserialize)]
                struct Cyclonedx {
                    #[serde(rename = "bomFormat")]
                    bom_format: String,
                }
                let expected = "a CycloneDX JSON document has `\"bomFormat\": \"CycloneDX\"`";
                let document: Cyclonedx = json(content, expected).map_err(invalid)?;
                if document.bom_format != "CycloneDX" {
                    return Err(invalid(expected.to_string()));
                }
                Ok(ReportEncoding::Json)
            } else {
                xml_root(content, &["bom"]).map_err(invalid)?;
                Ok(ReportEncoding::Xml)
            }
        }
    }
}

/// What `T` names of a JSON object. The rest is read and not kept: a report of 50 MiB can take twenty times that once in
/// memory. `expected` is what to say when the object isn't as `T` has it.
fn json<T: DeserializeOwned>(content: &[u8], expected: &str) -> Result<T, String> {
    if content.trim_ascii_start().first() != Some(&b'{') {
        serde_json::from_slice::<IgnoredAny>(content)
            .map_err(|e| format!("it is not JSON ({e})"))?;
        return Err("it is not a JSON object".to_string());
    }
    serde_json::from_slice(content).map_err(|e| match e.classify() {
        serde_json::error::Category::Data => expected.to_string(),
        _ => format!("it is not JSON ({e})"),
    })
}

fn element_name(element: &quick_xml::events::BytesStart) -> String {
    element.local_name().into_inner().to_string()
}

/// A well-formed XML document, without a DOCTYPE, whose root element is one of `roots`.
fn xml_root(content: &[u8], roots: &[&str]) -> Result<(), String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_reader(content);
    let mut root: Option<String> = None;
    let mut depth: usize = 0;
    loop {
        let event = reader
            .read_event()
            .map_err(|e| format!("it is not well-formed XML ({e})"))?;
        match event {
            Event::DocType(_) => return Err("a DOCTYPE is not allowed".to_string()),
            Event::Start(_) | Event::Empty(_) if depth == 0 && root.is_some() => {
                return Err("it has more than one root element".to_string());
            }
            Event::Start(element) => {
                if depth == 0 {
                    root = Some(element_name(&element));
                }
                depth += 1;
            }
            Event::Empty(element) => {
                if depth == 0 {
                    root = Some(element_name(&element));
                }
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Text(text) if depth == 0 && !text.clone().into_inner().trim().is_empty() => {
                return Err("it has text outside its root element".to_string());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if depth != 0 {
        return Err("it is not well-formed XML (an element is never closed)".to_string());
    }
    match root {
        Some(name) if roots.contains(&name.as_str()) => Ok(()),
        Some(name) => Err(format!(
            "its root element is <{name}>, not <{}>",
            roots.join("> or <")
        )),
        None => Err("it has no root element".to_string()),
    }
}

/// A report a job attached.
#[derive(Debug, Clone, PartialEq)]
pub struct JobReport {
    pub id: Uuid,
    pub job_id: Uuid,
    pub pipeline_id: Uuid,
    pub repository_id: Uuid,
    pub format: ReportFormat,
    pub name: String,
    pub encoding: ReportEncoding,
    /// Relative to `STORAGE_ROOT`.
    pub disk_path: String,
    pub size_bytes: i64,
    pub created_at: DateTime<Utc>,
}

/// What saving a report did: the report kept, and the file of the one it replaced, if any.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedReport {
    pub report: JobReport,
    pub replaced_disk_path: Option<String>,
}

#[async_trait]
pub trait JobReportStorePort: Send + Sync {
    /// Keeps `report`, in place of the job's earlier one of the same format and name, which keeps its id.
    async fn save(&self, report: &JobReport) -> Result<SavedReport, DomainError>;
    async fn find(&self, id: Uuid) -> Result<Option<JobReport>, DomainError>;
    async fn list_for_pipeline(&self, pipeline_id: Uuid) -> Result<Vec<JobReport>, DomainError>;
    async fn count_for_job(&self, job_id: Uuid) -> Result<usize, DomainError>;
}

/// Where the reports' files live.
#[async_trait]
pub trait JobReportStoragePort: Send + Sync {
    fn disk_path(&self, repository_id: Uuid, report_id: Uuid, encoding: ReportEncoding) -> String;
    fn absolute_path(&self, disk_path: &str) -> PathBuf;
    async fn write(&self, disk_path: &str, content: &[u8]) -> Result<(), DomainError>;
    async fn delete(&self, disk_path: &str) -> Result<(), DomainError>;
    async fn delete_all_for_repository(&self, repository_id: Uuid) -> Result<(), DomainError>;
}

/// What every job token starts with, so that a log can hide one it was not told about.
pub const JOB_TOKEN_PREFIX: &str = "fgr_";
const JOB_TOKEN_HEX_CHARS: usize = 64;

/// `text` with every job token in it replaced with `***`. A job's own token is masked like a masked variable where the
/// runner masks its log; on Kubernetes the log is read once the job is over, and this hides it there.
pub fn mask_job_tokens(text: &str) -> String {
    let mut masked = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(JOB_TOKEN_PREFIX) {
        let after = &rest[start + JOB_TOKEN_PREFIX.len()..];
        let hex = after
            .bytes()
            .take(JOB_TOKEN_HEX_CHARS)
            .take_while(u8::is_ascii_hexdigit)
            .count();
        masked.push_str(&rest[..start]);
        if hex == JOB_TOKEN_HEX_CHARS {
            masked.push_str("***");
            rest = &after[JOB_TOKEN_HEX_CHARS..];
        } else {
            masked.push_str(JOB_TOKEN_PREFIX);
            rest = after;
        }
    }
    masked.push_str(rest);
    masked
}

/// The token a job's script gets as `CI_JOB_TOKEN`: it attaches reports to that job, and only while it runs. Only its
/// hash is kept.
#[async_trait]
pub trait JobTokenPort: Send + Sync {
    async fn issue(&self, job_id: Uuid, token_hash: &str) -> Result<(), DomainError>;
    /// The job a token belongs to, while it is pending or running; `None` for an unknown token or a finished job.
    async fn unfinished_job(&self, token_hash: &str) -> Result<Option<Uuid>, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(format: ReportFormat, content: &str) -> String {
        match check_report(format, content.as_bytes()) {
            Err(DomainError::Validation(message)) => message,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn each_format_reads_its_own_shape() {
        use ReportFormat::*;
        let ok = |format, content: &str| check_report(format, content.as_bytes()).unwrap();
        assert_eq!(
            ok(Sarif, r#"{"version":"2.1.0","runs":[]}"#),
            ReportEncoding::Json
        );
        assert_eq!(
            ok(Lcov, "TN:\nSF:src/lib.rs\nDA:1,1\nend_of_record\n"),
            ReportEncoding::Text
        );
        assert_eq!(
            ok(
                Cobertura,
                r#"<?xml version="1.0"?><coverage line-rate="0.8"><packages/></coverage>"#
            ),
            ReportEncoding::Xml
        );
        assert_eq!(
            ok(
                Junit,
                "<testsuite name='a' tests='1'><testcase name='x'/></testsuite>"
            ),
            ReportEncoding::Xml
        );
        assert_eq!(ok(Junit, "\u{feff}<testsuites/>"), ReportEncoding::Xml);
        assert_eq!(
            ok(
                Cyclonedx,
                r#" {"bomFormat":"CycloneDX","specVersion":"1.6"}"#
            ),
            ReportEncoding::Json
        );
        assert_eq!(
            ok(
                Cyclonedx,
                r#"<bom xmlns="http://cyclonedx.org/schema/bom/1.6" version="1"/>"#
            ),
            ReportEncoding::Xml
        );
    }

    #[test]
    fn a_report_of_another_shape_is_refused_with_the_reason() {
        use ReportFormat::*;
        assert!(reason(Sarif, "{}").contains("`version` and a `runs` array"));
        assert!(
            reason(Sarif, "not json")
                .starts_with("this is not a valid SARIF report: it is not JSON")
        );
        assert!(reason(Lcov, "hello").contains("`SF:` lines"));
        assert!(
            reason(Junit, "<coverage/>")
                .ends_with("its root element is <coverage>, not <testsuites> or <testsuite>")
        );
        assert!(reason(Junit, "<testsuite><testcase></testsuite>").contains("not well-formed XML"));
        assert!(reason(Junit, "<testsuite/><testsuite/>").contains("more than one root"));
        assert!(reason(Cobertura, "").ends_with("it is empty"));
        assert!(reason(Cyclonedx, r#"{"bomFormat":"SPDX"}"#).contains("bomFormat"));
    }

    #[test]
    fn an_xml_report_cannot_declare_entities() {
        let xxe = r#"<?xml version="1.0"?><!DOCTYPE t [<!ENTITY x SYSTEM "file:///etc/passwd">]><testsuite>&x;</testsuite>"#;
        assert!(reason(ReportFormat::Junit, xxe).ends_with("a DOCTYPE is not allowed"));
    }

    #[test]
    fn a_job_token_is_hidden_wherever_it_is() {
        let token = format!("{JOB_TOKEN_PREFIX}{}", "ab12".repeat(16));
        let log = format!("curl -H 'Authorization: Bearer {token}'\n{token}x fgr_short fgr_");
        assert_eq!(
            mask_job_tokens(&log),
            "curl -H 'Authorization: Bearer ***'\n***x fgr_short fgr_"
        );
        assert_eq!(mask_job_tokens("nothing é here"), "nothing é here");
    }

    #[test]
    fn a_format_and_a_name_are_checked() {
        assert_eq!(ReportFormat::parse("junit").unwrap(), ReportFormat::Junit);
        assert!(ReportFormat::parse("JUnit").is_err());
        for name in ["unit", "e2e-tests", "coverage.rust", "a_b"] {
            check_report_name(name).unwrap();
        }
        for name in ["", ".hidden", "../x", "a/b", "a b", &"x".repeat(101)] {
            assert!(check_report_name(name).is_err(), "{name}");
        }
    }

    #[test]
    fn json_is_read_whole_even_though_little_of_it_is_kept() {
        use ReportFormat::*;
        assert!(reason(Sarif, r#"{"version":"2.1.0","runs":[}"#).contains("it is not JSON"));
        assert!(reason(Sarif, r#"{"version":2,"runs":[]}"#).contains("`version` and a `runs`"));
        assert!(reason(Sarif, "[1, 2]").contains("it is not a JSON object"));
        assert!(reason(Cyclonedx, r#"{"bomFormat":"SPDX"}"#).contains("bomFormat"));
    }
}
