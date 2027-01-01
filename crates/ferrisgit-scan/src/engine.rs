//! Runs the analysers over a checkout.

use std::io;

use crate::checkout::Checkout;
use crate::finding::{Finding, Identified, identify};

/// More than anybody reads, and it bounds what the server has to keep.
pub const MAX_FINDINGS: usize = 5000;

/// One kind of analysis. A new one implements this and joins `analysers::all`.
pub trait Analyser: Sync {
    /// Names its results from one scan to the next, so it never changes once released: lowercase words with `-`.
    fn name(&self) -> &'static str;

    /// Adds what it finds, best in the order of the files. An error says why it couldn't finish: what it already found is
    /// kept.
    fn analyse(&self, checkout: &Checkout, findings: &mut Findings) -> io::Result<()>;
}

/// What an analyser found so far.
#[derive(Default)]
pub struct Findings {
    kept: Vec<Finding>,
    truncated: bool,
}

impl Findings {
    pub fn add(&mut self, finding: Finding) {
        if self.kept.len() < MAX_FINDINGS {
            self.kept.push(finding);
        } else {
            self.truncated = true;
        }
    }
}

/// What came of an analyser.
#[derive(Debug, PartialEq, Eq)]
pub struct Analysis {
    pub analyser: &'static str,
    pub findings: Vec<Identified>,
    /// Why the findings may not be all there. Without it, a finding of a previous scan that isn't here is gone.
    pub problem: Option<String>,
}

/// Runs every analyser, at the same time. One that fails or panics doesn't stop the others.
pub fn run(analysers: &[Box<dyn Analyser>], checkout: &Checkout) -> Vec<Analysis> {
    std::thread::scope(|scope| {
        let running: Vec<_> = analysers
            .iter()
            .map(|analyser| {
                (
                    analyser.name(),
                    scope.spawn(|| analyse(&**analyser, checkout)),
                )
            })
            .collect();
        running
            .into_iter()
            .map(|(name, thread)| {
                thread.join().unwrap_or_else(|_| Analysis {
                    analyser: name,
                    findings: Vec::new(),
                    problem: Some("it stopped on a bug of its own".to_string()),
                })
            })
            .collect()
    })
}

fn analyse(analyser: &dyn Analyser, checkout: &Checkout) -> Analysis {
    let mut findings = Findings::default();
    let outcome = analyser.analyse(checkout, &mut findings);
    Analysis {
        analyser: analyser.name(),
        problem: match outcome {
            Err(error) => Some(error.to_string()),
            Ok(()) if findings.truncated => {
                Some(format!("only the first {MAX_FINDINGS} findings are kept"))
            }
            Ok(()) => None,
        },
        findings: identify(findings.kept),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finding::{Rule, Severity};
    use globset::GlobSet;
    use std::sync::Arc;

    struct Fake(&'static str, fn(&mut Findings) -> io::Result<()>);

    impl Analyser for Fake {
        fn name(&self) -> &'static str {
            self.0
        }
        fn analyse(&self, _: &Checkout, findings: &mut Findings) -> io::Result<()> {
            self.1(findings)
        }
    }

    fn found(count: usize, findings: &mut Findings) {
        let rule = Arc::new(Rule {
            id: "rule".to_string(),
            title: String::new(),
            help: String::new(),
            url: None,
            severity: Severity::Low,
        });
        for index in 0..count {
            findings.add(Finding {
                rule: rule.clone(),
                message: String::new(),
                path: "a".to_string(),
                lines: None,
                subject: index.to_string(),
            });
        }
    }

    #[test]
    fn an_analyser_that_fails_panics_or_finds_too_much_says_so_and_stops_no_other() {
        let analysers: Vec<Box<dyn Analyser>> = vec![
            Box::new(Fake("panics", |_| panic!("on purpose"))),
            Box::new(Fake("fails", |findings| {
                found(1, findings);
                Err(io::Error::other("the disk is gone"))
            })),
            Box::new(Fake("floods", |findings| {
                found(MAX_FINDINGS + 1, findings);
                Ok(())
            })),
            Box::new(Fake("full", |findings| {
                found(MAX_FINDINGS, findings);
                Ok(())
            })),
        ];
        let root = tempfile::tempdir().unwrap();
        let checkout = Checkout::open(root.path(), &GlobSet::empty()).unwrap();
        let outcomes: Vec<_> = run(&analysers, &checkout)
            .into_iter()
            .map(|a| (a.analyser, a.findings.len(), a.problem))
            .collect();
        let problem = |text: &str| Some(text.to_string());
        assert_eq!(
            outcomes,
            [
                ("panics", 0, problem("it stopped on a bug of its own")),
                ("fails", 1, problem("the disk is gone")),
                (
                    "floods",
                    MAX_FINDINGS,
                    problem("only the first 5000 findings are kept")
                ),
                ("full", MAX_FINDINGS, None),
            ]
        );
    }
}
