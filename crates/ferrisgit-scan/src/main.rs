use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use globset::{Glob, GlobSet, GlobSetBuilder};

use ferrisgit_scan::checkout::Checkout;
use ferrisgit_scan::engine::Analysis;
use ferrisgit_scan::finding::Severity;
use ferrisgit_scan::{analysers, engine, sarif};

/// Analyses the code of a folder and lists what it finds.
///
/// Exits with 0, with 1 when --fail-on is reached, and with 2 when the analysis could not be done or finished.
#[derive(Parser)]
#[command(name = "ferrisgit-scan", version)]
struct Cli {
    /// The folder to analyse
    #[arg(default_value = ".")]
    folder: PathBuf,
    /// Also write the findings to this file, in the SARIF format
    #[arg(long, value_name = "FILE")]
    sarif: Option<PathBuf>,
    /// Leave out the files whose path matches, such as 'vendor/**'. Can be repeated
    #[arg(long, value_name = "GLOB")]
    exclude: Vec<Glob>,
    /// Fail when there is a finding of this severity or above
    #[arg(long, value_name = "SEVERITY")]
    fail_on: Option<Severity>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match scan(&cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("ferrisgit-scan: {error}");
            ExitCode::from(2)
        }
    }
}

fn scan(cli: &Cli) -> io::Result<ExitCode> {
    let checkout = Checkout::open(&cli.folder, &excluded(&cli.exclude)?)?;
    let analyses = engine::run(&analysers::all(), &checkout);
    if let Some(file) = &cli.sarif {
        write_sarif(file, &analyses)?;
    }
    print(&analyses, checkout.files().len())?;

    let mut severities = analyses
        .iter()
        .flat_map(|analysis| &analysis.findings)
        .map(|found| found.finding.rule.severity);
    Ok(if analyses.iter().any(|a| a.problem.is_some()) {
        ExitCode::from(2)
    } else if severities.any(|severity| cli.fail_on.is_some_and(|limit| severity >= limit)) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn excluded(globs: &[Glob]) -> io::Result<GlobSet> {
    let mut set = GlobSetBuilder::new();
    for glob in globs {
        set.add(glob.clone());
    }
    set.build().map_err(io::Error::other)
}

fn write_sarif(file: &Path, analyses: &[Analysis]) -> io::Result<()> {
    let log = serde_json::to_vec(&sarif::log(analyses))?;
    std::fs::write(file, log)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", file.display())))
}

fn print(analyses: &[Analysis], files: usize) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let mut count = 0;
    for analysis in analyses {
        for found in &analysis.findings {
            let finding = &found.finding;
            let line = finding.lines.map(|lines| format!(":{}", lines.first));
            let text = format!(
                "{}{}: {}: {} [{}]",
                finding.path,
                line.unwrap_or_default(),
                finding.rule.severity.as_str(),
                finding.message,
                finding.rule.id
            );
            writeln!(out, "{}", printable(&text))?;
            count += 1;
        }
        if let Some(problem) = &analysis.problem {
            let text = format!("{} did not finish: {problem}", analysis.analyser);
            eprintln!("ferrisgit-scan: {}", printable(&text));
        }
    }
    let plural = |count: usize| if count == 1 { "" } else { "s" };
    writeln!(
        out,
        "{count} finding{} in {files} file{}.",
        plural(count),
        plural(files)
    )
}

/// The name of a file is chosen by whoever commits it: it can't clear or colour the reader's terminal.
fn printable(text: &str) -> String {
    text.replace(char::is_control, "\u{fffd}")
}
