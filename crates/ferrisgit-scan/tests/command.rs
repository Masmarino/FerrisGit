//! The command as a pipeline's job runs it.

use std::path::Path;
use std::process::{Command, Output};

use ferrisgit_domain::job_reports::{ReportFormat, check_report};

fn scan(folder: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ferrisgit-scan"))
        .arg(folder)
        .args(args)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// A folder with a merge conflict in `src/lib.rs`, on lines 2 to 6.
fn conflicted() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let (open, close) = ("<".repeat(7), ">".repeat(7));
    let text =
        format!("fn a() {{}}\n{open} HEAD\nfn b() {{}}\n=======\nfn c() {{}}\n{close} other\n");
    std::fs::create_dir(folder.path().join("src")).unwrap();
    std::fs::write(folder.path().join("src/lib.rs"), text).unwrap();
    std::fs::write(folder.path().join("README.md"), "Title\n=======\n").unwrap();
    folder
}

#[test]
fn findings_are_listed_and_written_as_sarif() {
    let folder = conflicted();
    let results = tempfile::tempdir().unwrap();
    let file = results.path().join("scan.sarif");
    let output = scan(folder.path(), &["--sarif", file.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout(&output),
        "src/lib.rs:2: high: This merge conflict was committed before it was resolved. [conflict-marker]\n\
         1 finding in 2 files.\n"
    );
    let report = std::fs::read(file).unwrap();
    check_report(ReportFormat::Sarif, &report).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&report).unwrap();
    let result = &report["runs"][0]["results"][0];
    assert_eq!(result["ruleId"], "conflict-marker");
    let region = &result["locations"][0]["physicalLocation"]["region"];
    assert_eq!(region["startLine"], 2);
    assert_eq!(region["endLine"], 6);
}

#[test]
fn the_exit_code_follows_the_severity_asked_for() {
    let folder = conflicted();
    let code = |args: &[&str]| scan(folder.path(), args).status.code();
    assert_eq!(code(&["--fail-on", "low"]), Some(1));
    assert_eq!(code(&["--fail-on", "high"]), Some(1));
    assert_eq!(code(&["--fail-on", "critical"]), Some(0));
    assert_eq!(code(&["--fail-on", "low", "--exclude", "src/**"]), Some(0));
}

#[test]
fn what_cannot_be_done_exits_with_2_and_says_why() {
    let folder = conflicted();
    let missing = scan(&folder.path().join("missing"), &[]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("is not a folder"));
    let unwritable = folder.path().join("missing/scan.sarif");
    let unwritable = scan(folder.path(), &["--sarif", unwritable.to_str().unwrap()]);
    assert_eq!(unwritable.status.code(), Some(2));
    assert_eq!(
        scan(folder.path(), &["--fail-on", "huge"]).status.code(),
        Some(2)
    );
}
