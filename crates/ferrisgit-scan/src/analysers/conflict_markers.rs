//! Merge conflicts committed before they were resolved.

use std::io;
use std::sync::Arc;

use crate::checkout::Checkout;
use crate::engine::{Analyser, Findings};
use crate::finding::{Finding, Lines, Rule, Severity};

pub struct ConflictMarkers;

impl Analyser for ConflictMarkers {
    fn name(&self) -> &'static str {
        "conflict-markers"
    }

    fn analyse(&self, checkout: &Checkout, findings: &mut Findings) -> io::Result<()> {
        let rule = Arc::new(Rule {
            id: "conflict-marker".to_string(),
            title: "Unresolved merge conflict".to_string(),
            help: "Git wrote both versions of these lines between `<<<<<<<` and `>>>>>>>`, for someone to choose. \
                   Keep the right lines and delete the three markers."
                .to_string(),
            url: None,
            severity: Severity::High,
        });
        for file in checkout.files() {
            let Some(text) = file.text()? else { continue };
            for (lines, subject) in conflicts(&text) {
                findings.add(Finding {
                    rule: rule.clone(),
                    message: "This merge conflict was committed before it was resolved."
                        .to_string(),
                    path: file.path.clone(),
                    lines: Some(lines),
                    subject,
                });
            }
        }
        Ok(())
    }
}

/// The three markers have to follow each other: a line of `=======` alone underlines a title in some formats.
fn conflicts(text: &str) -> Vec<(Lines, String)> {
    let mut found = Vec::new();
    let mut open: Option<(usize, bool)> = None;
    let lines: Vec<&str> = text.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        open = match open {
            _ if is_marker(line, "<<<<<<<") => Some((index, false)),
            Some((start, false)) if *line == "=======" => Some((start, true)),
            Some((start, true)) if is_marker(line, ">>>>>>>") => {
                let place = Lines {
                    first: line_number(start),
                    last: line_number(index),
                };
                found.push((place, lines[start..=index].join("\n")));
                None
            }
            other => other,
        };
    }
    found
}

fn is_marker(line: &str, marker: &str) -> bool {
    line.strip_prefix(marker)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

fn line_number(index: usize) -> u32 {
    u32::try_from(index + 1).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(text: &str) -> Vec<(u32, u32)> {
        let found = conflicts(text).into_iter();
        found.map(|(lines, _)| (lines.first, lines.last)).collect()
    }

    // Built here, or this file would be a finding of its own.
    fn conflict(ours: &str, theirs: &str) -> String {
        let (open, close) = ("<".repeat(7), ">".repeat(7));
        format!("{open} HEAD\n{ours}\n=======\n{theirs}\n{close} feature\n")
    }

    #[test]
    fn each_conflict_is_found_from_its_first_marker_to_its_last() {
        let text = format!(
            "start\n{}between\n{}",
            conflict("a", "b"),
            conflict("c\nd", "")
        );
        assert_eq!(places(&text), [(2, 6), (8, 13)]);
        assert_eq!(places(&text.replace('\n', "\r\n")), [(2, 6), (8, 13)]);
        // The style that also shows the common ancestor.
        let diff3 = conflict("a", "b").replace("\n=======", "\n||||||| base\nz\n=======");
        assert_eq!(places(&diff3), [(1, 7)]);
    }

    #[test]
    fn a_marker_alone_is_not_a_conflict() {
        let (open, close) = ("<".repeat(7), ">".repeat(7));
        for text in [
            "Title\n=======\n".to_string(),
            format!("{open} HEAD\na\n"),
            format!("=======\n{close} feature\n"),
            format!("{open}<\n=======\n{close}>\n"),
            format!("  {open} HEAD\n=======\n  {close} b\n"),
        ] {
            assert_eq!(places(&text), [], "{text}");
        }
    }
}
