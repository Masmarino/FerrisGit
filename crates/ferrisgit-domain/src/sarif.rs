//! Reads the findings of a SARIF report. Only those of `ferrisgit-scan`, which identifies them: the runs of other tools
//! are passed over.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use percent_encoding::percent_decode_str;
use serde::de::{IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::finding::{Analysis, Finding, Lines, MAX_FINDINGS, Rule, Severity};

const TOOL: &str = "ferrisgit-scan";
const FINGERPRINT: &str = "ferrisgitScan/v1";

const MAX_RUNS: usize = 50;
const MAX_ID_CHARS: usize = 200;
const MAX_TITLE_CHARS: usize = 300;
const MAX_MESSAGE_CHARS: usize = 2000;
const MAX_HELP_CHARS: usize = 20_000;
const MAX_URL_CHARS: usize = 2000;
const MAX_PATH_CHARS: usize = 4096;

/// The first `N` of an array. The others are read and not kept: a small report can hold millions of empty results.
#[derive(Debug)]
struct First<T, const N: usize> {
    items: Vec<T>,
    more: bool,
}

impl<T, const N: usize> Default for First<T, N> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            more: false,
        }
    }
}

impl<'de, T: Deserialize<'de>, const N: usize> Deserialize<'de> for First<T, N> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Items<T, const N: usize>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for Items<T, N> {
            type Value = First<T, N>;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an array")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut array: A) -> Result<Self::Value, A::Error> {
                let mut first = First::default();
                while first.items.len() < N {
                    match array.next_element()? {
                        Some(item) => first.items.push(item),
                        None => return Ok(first),
                    }
                }
                while array.next_element::<IgnoredAny>()?.is_some() {
                    first.more = true;
                }
                Ok(first)
            }
        }

        deserializer.deserialize_seq(Items(PhantomData))
    }
}

#[derive(Deserialize)]
struct Log {
    runs: First<Run, MAX_RUNS>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    tool: Tool,
    automation_details: Option<AutomationDetails>,
    invocations: Option<First<Invocation, 10>>,
    results: Option<First<SarifResult, MAX_FINDINGS>>,
}

#[derive(Deserialize)]
struct Tool {
    driver: Driver,
}

#[derive(Deserialize)]
struct Driver {
    name: String,
    rules: Option<First<Descriptor, MAX_FINDINGS>>,
}

#[derive(Deserialize)]
struct AutomationDetails {
    id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Invocation {
    execution_successful: bool,
    tool_execution_notifications: Option<First<Notification, 10>>,
}

#[derive(Deserialize)]
struct Notification {
    message: Option<Text>,
}

#[derive(Deserialize)]
struct Text {
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    id: String,
    short_description: Option<Text>,
    help: Option<Help>,
    help_uri: Option<String>,
}

#[derive(Deserialize)]
struct Help {
    markdown: Option<String>,
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifResult {
    rule_id: Option<String>,
    message: Option<Text>,
    locations: Option<First<Location, 1>>,
    partial_fingerprints: Option<HashMap<String, String>>,
    properties: Option<Properties>,
}

#[derive(Deserialize)]
struct Properties {
    severity: Option<Severity>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Location {
    physical_location: Option<PhysicalLocation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PhysicalLocation {
    artifact_location: Option<ArtifactLocation>,
    region: Option<Region>,
}

#[derive(Deserialize)]
struct ArtifactLocation {
    uri: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Region {
    start_line: Option<i32>,
    end_line: Option<i32>,
}

/// The analyses of a report, by analyser. Those of the same analyser are put together. An error says what isn't as
/// `ferrisgit-scan` writes it.
pub fn analyses(content: &[u8]) -> Result<Vec<Analysis>, String> {
    let content = content.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(content);
    let log: Log = serde_json::from_slice(content).map_err(|e| e.to_string())?;
    let mut analyses: BTreeMap<String, Analysis> = BTreeMap::new();
    for run in log.runs.items {
        if run.tool.driver.name != TOOL {
            continue;
        }
        let Some(analysis) = analysis(run) else {
            continue;
        };
        match analyses.get_mut(&analysis.source) {
            Some(earlier) => {
                earlier.findings.extend(analysis.findings);
                earlier.problem = earlier.problem.take().or(analysis.problem);
            }
            None => {
                analyses.insert(analysis.source.clone(), analysis);
            }
        }
    }
    let mut analyses: Vec<_> = analyses.into_values().collect();
    for analysis in &mut analyses {
        let mut seen = HashSet::new();
        analysis
            .findings
            .retain(|finding| seen.insert(finding.fingerprint.clone()));
        if analysis.findings.len() > MAX_FINDINGS {
            analysis.findings.truncate(MAX_FINDINGS);
            analysis.problem.get_or_insert_with(too_many);
        }
    }
    Ok(analyses)
}

fn too_many() -> String {
    format!("only the first {MAX_FINDINGS} findings are kept")
}

/// `None` for a run that doesn't name its analyser.
fn analysis(run: Run) -> Option<Analysis> {
    let source = run.automation_details?.id?;
    let analyser = source.strip_prefix(TOOL)?.strip_prefix('/')?;
    if analyser.is_empty()
        || source.len() > MAX_ID_CHARS
        || !analyser
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return None;
    }

    let mut problem = run
        .invocations
        .unwrap_or_default()
        .items
        .into_iter()
        .find(|invocation| !invocation.execution_successful)
        .map(|invocation| {
            let notifications = invocation.tool_execution_notifications.unwrap_or_default();
            notifications
                .items
                .into_iter()
                .find_map(|notification| notification.message?.text)
                .map_or_else(
                    || "the analysis failed".to_string(),
                    |text| clean(&text, MAX_MESSAGE_CHARS),
                )
        });

    let rules: HashMap<String, Arc<Rule>> = run
        .tool
        .driver
        .rules
        .unwrap_or_default()
        .items
        .into_iter()
        .map(|descriptor| (descriptor.id.clone(), Arc::new(rule(descriptor))))
        .collect();
    let results = run.results.unwrap_or_default();
    let count = results.items.len();
    let findings: Vec<Finding> = results
        .items
        .into_iter()
        .filter_map(|result| finding(result, &rules))
        .collect();
    if results.more {
        problem.get_or_insert_with(too_many);
    }
    let unread = count - findings.len();
    if unread > 0 {
        problem.get_or_insert_with(|| format!("{unread} results could not be read"));
    }
    Some(Analysis {
        source,
        findings,
        problem,
    })
}

fn rule(descriptor: Descriptor) -> Rule {
    let text = |text: Option<Text>| text.and_then(|text| text.text).unwrap_or_default();
    let help = descriptor
        .help
        .and_then(|help| help.markdown.or(help.text))
        .unwrap_or_default();
    Rule {
        id: clean(&descriptor.id, MAX_ID_CHARS),
        title: clean(&text(descriptor.short_description), MAX_TITLE_CHARS),
        help: clean(&help, MAX_HELP_CHARS),
        url: descriptor.help_uri.filter(|url| is_web_address(url)),
    }
}

/// The report is written by a job: its links are only followed to the web.
fn is_web_address(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && url.len() <= MAX_URL_CHARS
        && !url.contains(|c: char| c.is_control() || c.is_whitespace())
}

/// `None` without what places and recognises it.
fn finding(result: SarifResult, rules: &HashMap<String, Arc<Rule>>) -> Option<Finding> {
    let fingerprint = result.partial_fingerprints?.remove(FINGERPRINT)?;
    if fingerprint.len() != 64
        || !fingerprint
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let rule = rules.get(&result.rule_id?)?.clone();
    let place = result
        .locations?
        .items
        .into_iter()
        .next()?
        .physical_location?;
    let lines = place.region.and_then(|region| {
        let first = region.start_line.filter(|line| *line > 0)?;
        let last = region.end_line.unwrap_or(first).max(first);
        Some(Lines { first, last })
    });
    Some(Finding {
        fingerprint,
        rule,
        severity: result.properties?.severity?,
        message: clean(&result.message?.text?, MAX_MESSAGE_CHARS),
        path: path(&place.artifact_location?.uri?)?,
        lines,
    })
}

/// The path of a relative URI, which stays inside the repository.
fn path(uri: &str) -> Option<String> {
    let path = percent_decode_str(uri).decode_utf8().ok()?;
    let inside = !path.is_empty()
        && !path.contains('\0')
        && path.chars().count() <= MAX_PATH_CHARS
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."));
    inside.then(|| path.into_owned())
}

/// At most `max` characters, without the one PostgreSQL doesn't store.
fn clean(text: &str, max: usize) -> String {
    text.chars().filter(|c| *c != '\0').take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn result(fingerprint: char, uri: &str) -> Value {
        json!({
            "ruleId": "a-rule",
            "message": { "text": "It is\u{0} wrong." },
            "locations": [{ "physicalLocation": {
                "artifactLocation": { "uri": uri, "uriBaseId": "%SRCROOT%" },
                "region": { "startLine": 3, "endLine": 5 },
            } }],
            "partialFingerprints": { FINGERPRINT: fingerprint.to_string().repeat(64) },
            "properties": { "severity": "high" },
        })
    }

    fn run(analyser: &str, results: Vec<Value>) -> Value {
        json!({
            "tool": { "driver": { "name": TOOL, "rules": [{
                "id": "a-rule",
                "shortDescription": { "text": "A rule" },
                "help": { "text": "Plain", "markdown": "Do `this`." },
                "helpUri": "https://example.com/a-rule",
            }] } },
            "automationDetails": { "id": format!("{TOOL}/{analyser}") },
            "invocations": [{ "executionSuccessful": true }],
            "results": results,
        })
    }

    fn read(runs: Vec<Value>) -> Vec<Analysis> {
        let log = json!({ "version": "2.1.0", "runs": runs });
        analyses(log.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn a_finding_is_read_with_its_rule_and_its_place() {
        let analyses = read(vec![run(
            "secrets",
            vec![result('a', "src/%C3%A9t%C3%A9.rs")],
        )]);
        assert_eq!(
            analyses,
            [Analysis {
                source: "ferrisgit-scan/secrets".to_string(),
                findings: vec![Finding {
                    fingerprint: "a".repeat(64),
                    rule: Arc::new(Rule {
                        id: "a-rule".to_string(),
                        title: "A rule".to_string(),
                        help: "Do `this`.".to_string(),
                        url: Some("https://example.com/a-rule".to_string()),
                    }),
                    severity: Severity::High,
                    message: "It is wrong.".to_string(),
                    path: "src/été.rs".to_string(),
                    lines: Some(Lines { first: 3, last: 5 }),
                }],
                problem: None,
            }]
        );
    }

    #[test]
    fn a_run_that_did_not_end_says_why() {
        let mut failed = run("secrets", vec![]);
        failed["invocations"] = json!([{
            "executionSuccessful": false,
            "toolExecutionNotifications": [{ "message": { "text": "the disk is gone" } }],
        }]);
        let mut silent = run("dependencies", vec![]);
        silent["invocations"] = json!([{ "executionSuccessful": false }]);
        let problems: Vec<_> = read(vec![failed, silent])
            .into_iter()
            .map(|analysis| (analysis.source, analysis.problem.unwrap()))
            .collect();
        assert_eq!(
            problems,
            [
                (
                    "ferrisgit-scan/dependencies".to_string(),
                    "the analysis failed".to_string()
                ),
                (
                    "ferrisgit-scan/secrets".to_string(),
                    "the disk is gone".to_string()
                ),
            ]
        );
    }

    #[test]
    fn what_cannot_be_recognised_or_placed_is_left_out_and_said() {
        let mut no_fingerprint = result('a', "a");
        no_fingerprint["partialFingerprints"] = json!({ FINGERPRINT: "A1" });
        let mut unknown_rule = result('b', "a");
        unknown_rule["ruleId"] = json!("other");
        let results = vec![
            no_fingerprint,
            unknown_rule,
            result('c', "../etc/passwd"),
            result('d', "/etc/passwd"),
            result('e', "a%00b"),
            result('f', "kept"),
        ];
        let analysis = read(vec![run("secrets", results)]).remove(0);
        assert_eq!(analysis.findings.len(), 1);
        assert_eq!(analysis.findings[0].path, "kept");
        assert_eq!(
            analysis.problem.as_deref(),
            Some("5 results could not be read")
        );
    }

    #[test]
    fn runs_of_one_analyser_are_one_analysis_and_a_twin_counts_once() {
        let analyses = read(vec![
            run("secrets", vec![result('a', "a"), result('a', "a")]),
            run("secrets", vec![result('a', "a"), result('b', "b")]),
        ]);
        assert_eq!(analyses.len(), 1);
        assert_eq!(analyses[0].findings.len(), 2);
        assert_eq!(analyses[0].problem, None);
    }

    #[test]
    fn past_the_limit_the_others_are_not_kept_and_it_is_said() {
        let mut many = run("secrets", vec![result('a', "a")]);
        many["results"] = Value::Array(vec![result('a', "a"); MAX_FINDINGS + 1]);
        let analysis = read(vec![many]).remove(0);
        assert_eq!(analysis.findings.len(), 1);
        assert_eq!(analysis.problem, Some(too_many()));
    }

    #[test]
    fn the_runs_of_other_tools_and_of_no_analyser_are_passed_over() {
        let mut other = run("secrets", vec![result('a', "a")]);
        other["tool"]["driver"]["name"] = json!("semgrep");
        let mut unnamed = run("secrets", vec![result('a', "a")]);
        unnamed.as_object_mut().unwrap().remove("automationDetails");
        let odd = run("Not A Name", vec![]);
        assert_eq!(read(vec![other, unnamed, odd]), []);
        assert!(analyses(br#"{"version":"2.1.0","runs":[{}]}"#).is_err());
    }

    #[test]
    fn a_rule_links_to_the_web_only() {
        assert!(is_web_address("HTTPS://example.com/é"));
        for url in ["javascript:alert(1)", "file:///etc", "https://a b", "é", ""] {
            assert!(!is_web_address(url), "{url}");
        }
    }
}
