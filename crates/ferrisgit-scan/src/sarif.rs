//! Writes the findings as SARIF 2.1.0.

use std::collections::BTreeMap;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

use crate::engine::Analysis;
use crate::finding::{Identified, Rule, Severity};

const TOOL: &str = "ferrisgit-scan";
const FINGERPRINT: &str = "ferrisgitScan/v1";
/// What a path keeps as is in a URI.
const PATH: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// One run per analyser: what each one found is compared with its own previous results, and a run says whether it went to
/// its end.
pub fn log(analyses: &[Analysis]) -> Value {
    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": analyses.iter().map(run).collect::<Vec<_>>(),
    })
}

fn run(analysis: &Analysis) -> Value {
    let rules: BTreeMap<&str, &Rule> = analysis
        .findings
        .iter()
        .map(|found| (found.finding.rule.id.as_str(), &*found.finding.rule))
        .collect();
    let mut invocation = json!({ "executionSuccessful": analysis.problem.is_none() });
    if let Some(problem) = &analysis.problem {
        invocation["toolExecutionNotifications"] =
            json!([{ "level": "error", "message": { "text": problem } }]);
    }
    json!({
        "tool": { "driver": {
            "name": TOOL,
            "semanticVersion": env!("CARGO_PKG_VERSION"),
            "informationUri": env!("CARGO_PKG_REPOSITORY"),
            "rules": rules.values().map(|rule| descriptor(rule)).collect::<Vec<_>>(),
        } },
        "automationDetails": { "id": format!("{TOOL}/{}", analysis.analyser) },
        "invocations": [invocation],
        "results": analysis.findings.iter().map(result).collect::<Vec<_>>(),
    })
}

fn descriptor(rule: &Rule) -> Value {
    let mut descriptor = json!({
        "id": rule.id,
        "shortDescription": { "text": rule.title },
        "help": { "text": rule.help, "markdown": rule.help },
        "defaultConfiguration": { "level": level(rule.severity) },
    });
    if let Some(url) = &rule.url {
        descriptor["helpUri"] = json!(url);
    }
    descriptor
}

fn result(found: &Identified) -> Value {
    let finding = &found.finding;
    let uri = utf8_percent_encode(&finding.path, PATH).to_string();
    let mut place = json!({ "artifactLocation": { "uri": uri, "uriBaseId": "%SRCROOT%" } });
    if let Some(lines) = finding.lines {
        place["region"] = json!({ "startLine": lines.first, "endLine": lines.last });
    }
    json!({
        "ruleId": finding.rule.id,
        "level": level(finding.rule.severity),
        "message": { "text": finding.message },
        "locations": [{ "physicalLocation": place }],
        "partialFingerprints": { FINGERPRINT: found.fingerprint },
        "properties": { "severity": finding.rule.severity.as_str() },
    })
}

/// SARIF has three levels only: the severity itself goes in the result's properties.
fn level(severity: Severity) -> &'static str {
    match severity {
        Severity::Critical | Severity::High => "error",
        Severity::Medium => "warning",
        Severity::Low | Severity::Info => "note",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finding::{Finding, Lines, identify};
    use ferrisgit_domain::job_reports::{ReportFormat, check_report};
    use std::sync::Arc;

    fn analysis(lines: Option<Lines>, problem: Option<&str>) -> Analysis {
        let rule = Rule {
            id: "a-rule".to_string(),
            title: "A rule".to_string(),
            help: "Do `this`.".to_string(),
            url: Some("https://example.com/a-rule".to_string()),
            severity: Severity::Medium,
        };
        let finding = Finding {
            rule: Arc::new(rule),
            message: "It is wrong.".to_string(),
            path: "src/été 100%.rs".to_string(),
            lines,
            subject: "x".to_string(),
        };
        Analysis {
            analyser: "an-analyser",
            findings: identify(vec![finding]),
            problem: problem.map(str::to_string),
        }
    }

    #[test]
    fn the_server_reads_back_what_is_written() {
        let whole = analysis(Some(Lines { first: 3, last: 5 }), None);
        let fingerprint = whole.findings[0].fingerprint.clone();
        let mut failed = analysis(None, Some("the disk is gone"));
        failed.analyser = "another-analyser";
        let content = log(&[whole, failed]).to_string();

        let read = ferrisgit_domain::sarif::analyses(content.as_bytes()).unwrap();
        let sources: Vec<_> = read.iter().map(|a| a.source.as_str()).collect();
        assert_eq!(
            sources,
            [
                "ferrisgit-scan/an-analyser",
                "ferrisgit-scan/another-analyser"
            ]
        );
        assert_eq!(read[0].problem, None);
        assert_eq!(read[1].problem.as_deref(), Some("the disk is gone"));
        let finding = &read[0].findings[0];
        assert_eq!(finding.fingerprint, fingerprint);
        assert_eq!(finding.path, "src/été 100%.rs");
        assert_eq!(finding.lines.map(|l| (l.first, l.last)), Some((3, 5)));
        assert_eq!(finding.severity.as_str(), "medium");
        assert_eq!(finding.rule.id, "a-rule");
        assert_eq!(read[1].findings[0].lines, None);
    }

    #[test]
    fn a_finding_is_written_with_its_rule_its_place_and_its_fingerprint() {
        let analysis = analysis(Some(Lines { first: 3, last: 5 }), None);
        let fingerprint = analysis.findings[0].fingerprint.clone();
        let log = log(&[analysis]);
        let run = &log["runs"][0];
        assert_eq!(run["automationDetails"]["id"], "ferrisgit-scan/an-analyser");
        assert_eq!(run["invocations"], json!([{ "executionSuccessful": true }]));
        assert_eq!(
            run["tool"]["driver"]["rules"],
            json!([{
                "id": "a-rule",
                "shortDescription": { "text": "A rule" },
                "help": { "text": "Do `this`.", "markdown": "Do `this`." },
                "helpUri": "https://example.com/a-rule",
                "defaultConfiguration": { "level": "warning" },
            }])
        );
        assert_eq!(
            run["results"],
            json!([{
                "ruleId": "a-rule",
                "level": "warning",
                "message": { "text": "It is wrong." },
                "locations": [{ "physicalLocation": {
                    "artifactLocation": { "uri": "src/%C3%A9t%C3%A9%20100%25.rs", "uriBaseId": "%SRCROOT%" },
                    "region": { "startLine": 3, "endLine": 5 },
                } }],
                "partialFingerprints": { "ferrisgitScan/v1": fingerprint },
                "properties": { "severity": "medium" },
            }])
        );
    }

    #[test]
    fn a_run_that_did_not_finish_says_why() {
        let log = log(&[analysis(None, Some("the disk is gone"))]);
        let run = &log["runs"][0];
        assert_eq!(run["invocations"][0]["executionSuccessful"], false);
        assert_eq!(
            run["invocations"][0]["toolExecutionNotifications"][0]["message"]["text"],
            "the disk is gone"
        );
        let place = &run["results"][0]["locations"][0]["physicalLocation"];
        assert!(place.get("region").is_none(), "{place}");
    }

    #[test]
    fn the_server_accepts_it_as_a_sarif_report() {
        for analyses in [vec![], vec![analysis(None, None)]] {
            let log = serde_json::to_vec(&log(&analyses)).unwrap();
            check_report(ReportFormat::Sarif, &log).unwrap();
        }
    }
}
