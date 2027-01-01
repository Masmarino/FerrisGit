//! What an analyser finds. The model is a small part of SARIF's, which it is written as.

use std::collections::HashMap;
use std::sync::Arc;

use sha2::{Digest, Sha256};

/// From the least to the most serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, clap::ValueEnum)]
pub enum Severity {
    Info,
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Low => "low",
            Severity::Medium => "medium",
            Severity::High => "high",
            Severity::Critical => "critical",
        }
    }
}

/// What a finding breaks. Its fields are owned because some analysers only know their rules once they run: for a
/// vulnerable dependency, the rule is the advisory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// Never changes once released: fingerprints are made of it.
    pub id: String,
    pub title: String,
    /// Why it matters and what to do, in Markdown.
    pub help: String,
    /// Where to read more.
    pub url: Option<String>,
    pub severity: Severity,
}

/// Lines of a file, from 1, the last one included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lines {
    pub first: u32,
    pub last: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub rule: Arc<Rule>,
    /// What is wrong here, in a sentence. Shown as text, never as Markdown.
    pub message: String,
    /// Relative to the checkout, with `/` on every system.
    pub path: String,
    /// `None` for the file as a whole.
    pub lines: Option<Lines>,
    /// What the finding is about, and what tells it from the others of its rule in the file: the code in question, or the
    /// name of a package. It has to survive an edit elsewhere in the file, so it holds no line number.
    pub subject: String,
}

/// A finding, and what recognises it from one scan to the next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identified {
    pub finding: Finding,
    pub fingerprint: String,
}

/// Sorts findings by place and gives each its fingerprint: the rule, the file and the subject, whose white space doesn't
/// count, so that neither moving the code nor indenting it makes a new finding. Several with the same three are told apart
/// by their order. A renamed file gets new ones.
pub fn identify(mut findings: Vec<Finding>) -> Vec<Identified> {
    findings.sort_by(|a, b| {
        (&a.path, a.lines, &a.rule.id, &a.subject).cmp(&(&b.path, b.lines, &b.rule.id, &b.subject))
    });
    let mut seen: HashMap<[u8; 32], u64> = HashMap::new();
    findings
        .into_iter()
        .map(|finding| {
            let subject = finding.subject.split_whitespace().collect::<Vec<_>>();
            let base = digest(&[&finding.rule.id, &finding.path, &subject.join(" ")]);
            let rank = seen.entry(base).or_default();
            let fingerprint = hex::encode(digest(&[&hex::encode(base), &rank.to_string()]));
            *rank += 1;
            Identified {
                finding,
                fingerprint,
            }
        })
        .collect()
}

/// The length of each part goes in too: `ab` and `c` are not `a` and `bc`.
fn digest(parts: &[&str]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(path: &str, line: u32, subject: &str) -> Finding {
        let rule = Rule {
            id: "rule".to_string(),
            title: String::new(),
            help: String::new(),
            url: None,
            severity: Severity::Low,
        };
        Finding {
            rule: Arc::new(rule),
            message: String::new(),
            path: path.to_string(),
            lines: Some(Lines {
                first: line,
                last: line,
            }),
            subject: subject.to_string(),
        }
    }

    fn fingerprints(findings: Vec<Finding>) -> Vec<String> {
        let identified = identify(findings);
        identified.into_iter().map(|f| f.fingerprint).collect()
    }

    #[test]
    fn a_fingerprint_survives_moving_and_indenting_the_code() {
        let before = fingerprints(vec![finding("a.rs", 3, "let x = 1;\nlet y = 2;")]);
        let after = fingerprints(vec![finding(
            "a.rs",
            90,
            "    let x = 1;\n\tlet y = 2;\r\n",
        )]);
        assert_eq!(before, after);
    }

    #[test]
    fn it_changes_with_the_file_the_rule_and_the_subject() {
        let mut other_rule = finding("a.rs", 1, "x");
        let mut rule = Rule::clone(&other_rule.rule);
        rule.id = "other".to_string();
        other_rule.rule = Arc::new(rule);
        let all = [
            finding("a.rs", 1, "x"),
            finding("b.rs", 1, "x"),
            finding("a.rs", 1, "y"),
            other_rule,
        ];
        let mut all: Vec<_> = all.map(|f| fingerprints(vec![f]).remove(0)).into();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn twins_are_told_apart_by_their_order_whatever_the_order_they_are_found_in() {
        let there = fingerprints(vec![finding("a.rs", 1, "x"), finding("a.rs", 5, "x")]);
        let back = fingerprints(vec![finding("a.rs", 5, "x"), finding("a.rs", 1, "x")]);
        assert_eq!(there, back);
        assert_ne!(there[0], there[1]);
        // The first one keeps its fingerprint when the second goes away.
        assert_eq!(fingerprints(vec![finding("a.rs", 1, "x")])[0], there[0]);
    }

    /// The server recognises findings by them: another value here would reopen every finding of every repository.
    #[test]
    fn a_fingerprint_never_changes_from_a_version_to_the_next() {
        assert_eq!(
            fingerprints(vec![finding("src/a.rs", 1, "let x = 1;")]),
            ["937eb153a96c1a2c7e853911e732b275a2b68057e593cb360cd579fcf552d2d5"]
        );
    }
}
