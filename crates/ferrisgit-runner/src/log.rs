//! What a job's log receives, without the secrets.

use std::sync::atomic::{AtomicU64, Ordering};

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use uuid::Uuid;

use crate::client::{ClaimedJob, RunnerClient};

pub struct JobLog<'a> {
    client: &'a RunnerClient,
    job_id: Uuid,
    /// The runner's token, which a failing `git clone` echoes, and the masked CI variables a step may print.
    secrets: Vec<&'a str>,
    lines: AtomicU64,
}

impl<'a> JobLog<'a> {
    pub fn new(client: &'a RunnerClient, job: &'a ClaimedJob) -> Self {
        let mut secrets = vec![client.token.as_str()];
        secrets.extend(job.masked_values.iter().map(String::as_str));
        Self {
            client,
            job_id: job.id,
            secrets,
            lines: AtomicU64::new(0),
        }
    }

    pub async fn line(&self, line: &str) {
        let redacted = redact_secrets(line, &self.secrets);
        let _ = self
            .client
            .append_logs(self.job_id, &format!("{redacted}\n"))
            .await;
        self.lines.fetch_add(1, Ordering::Relaxed);
    }

    /// How many lines were sent so far.
    pub fn sent(&self) -> u64 {
        self.lines.load(Ordering::Relaxed)
    }

    /// Sends each line of `output` as it comes. Bytes that aren't UTF-8, as Windows programs like to print, don't stop it.
    pub async fn forward(&self, output: impl AsyncRead + Unpin) {
        let mut output = BufReader::new(output);
        let mut line = Vec::new();
        while matches!(output.read_until(b'\n', &mut line).await, Ok(read) if read > 0) {
            let text = String::from_utf8_lossy(&line);
            self.line(text.trim_end_matches(['\n', '\r'])).await;
            line.clear();
        }
    }
}

/// Replaces every occurrence of the secrets in `line` with `***`. Secrets that overlap are hidden together: replaced one
/// after the other, the first would leave the end of the second readable. The server has the same function (`mask_values`).
fn redact_secrets(line: &str, secrets: &[&str]) -> String {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for value in secrets.iter().filter(|value| !value.is_empty()) {
        let mut from = 0;
        while let Some(at) = line[from..].find(value) {
            let start = from + at;
            spans.push((start, start + value.len()));
            // One character further, not after the value: it can overlap itself.
            from = start + value.chars().next().map_or(1, char::len_utf8);
        }
    }
    spans.sort_unstable();
    let mut masked = String::with_capacity(line.len());
    let mut end = 0;
    for (start, stop) in spans {
        if start >= end {
            masked.push_str(&line[end..start]);
            masked.push_str("***");
        }
        end = end.max(stop);
    }
    masked.push_str(&line[end..]);
    masked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_secrets_replaces_every_occurrence_of_a_secret() {
        let line =
            "fatal: could not read Username for 'http://runner:fgr_supersecret@host/o/r.git'";

        let redacted = redact_secrets(line, &["fgr_supersecret"]);

        assert!(!redacted.contains("fgr_supersecret"));
        assert_eq!(
            redacted,
            "fatal: could not read Username for 'http://runner:***@host/o/r.git'"
        );
    }

    #[test]
    fn redact_secrets_is_a_no_op_when_no_secret_appears_in_the_line() {
        let line = "Cloning into '.'...";

        assert_eq!(redact_secrets(line, &["fgr_supersecret"]), line);
    }

    #[test]
    fn redact_secrets_skips_empty_secrets() {
        let line = "some ordinary log output";

        assert_eq!(redact_secrets(line, &[""]), line);
    }

    #[test]
    fn redact_secrets_redacts_every_secret_in_the_list_independently() {
        let line = "token=fgr_supersecret masked_var=super-secret-db-password";

        let redacted = redact_secrets(line, &["fgr_supersecret", "super-secret-db-password"]);

        assert_eq!(redacted, "token=*** masked_var=***");
    }

    #[test]
    fn secrets_that_overlap_are_hidden_together() {
        assert_eq!(redact_secrets("x abcdef y", &["abcd", "cdef"]), "x *** y");
        assert_eq!(redact_secrets("ababa-é", &["aba", "é"]), "***-***");
    }

    #[test]
    fn a_secret_inside_a_longer_one_leaves_nothing_of_it_whatever_their_order() {
        let line = "token=abcdef, short=abc, none";

        for secrets in [["abc", "abcdef"], ["abcdef", "abc"]] {
            assert_eq!(redact_secrets(line, &secrets), "token=***, short=***, none");
        }
    }
}
