//! What a job's log receives, without the secrets.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::sync::Mutex;
use tokio::time::Instant;
use uuid::Uuid;

use crate::client::{ClaimedJob, RunnerClient};

/// Lines wait this long, or until there are this many bytes, and go together: the server writes the whole log again for
/// each piece it gets.
const FLUSH_AFTER: Duration = Duration::from_millis(500);
const FLUSH_BYTES: usize = 32 * 1024;
/// The end of a longer line is left out.
const MAX_LINE_BYTES: usize = 256 * 1024;

pub struct JobLog<'a> {
    client: &'a RunnerClient,
    job_id: Uuid,
    /// The runner's token, which a failing `git clone` echoes, and the masked CI variables a step may print.
    secrets: Vec<&'a str>,
    lines: AtomicU64,
    /// Lines to send, without their secrets.
    waiting: Mutex<String>,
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
            waiting: Mutex::default(),
        }
    }

    /// Sends the line at once, with those that wait.
    pub async fn line(&self, line: &str) {
        self.add(&redact_secrets(line, &self.secrets)).await;
        self.flush().await;
    }

    /// `redacted` no longer holds any secret.
    async fn add(&self, redacted: &str) {
        let mut waiting = self.waiting.lock().await;
        waiting.push_str(redacted);
        waiting.push('\n');
        self.lines.fetch_add(1, Ordering::Relaxed);
        if waiting.len() >= FLUSH_BYTES {
            self.send(&mut waiting).await;
        }
    }

    async fn flush(&self) {
        self.send(&mut *self.waiting.lock().await).await;
    }

    /// Holding the lock, so that pieces arrive in order.
    async fn send(&self, waiting: &mut String) {
        if !waiting.is_empty() {
            let _ = self.client.append_logs(self.job_id, waiting).await;
            waiting.clear();
        }
    }

    /// How many lines were written so far.
    pub fn sent(&self) -> u64 {
        self.lines.load(Ordering::Relaxed)
    }

    /// Sends the lines of `output` as they come. Bytes that aren't UTF-8, as Windows programs like to print, don't stop it.
    pub async fn forward(&self, output: impl AsyncRead + Unpin) {
        let mut output = BufReader::new(output);
        let mut line = Vec::new();
        let mut flush_at: Option<Instant> = None;
        loop {
            let next = async {
                match flush_at {
                    Some(at) => tokio::time::timeout_at(at, output.fill_buf()).await.ok(),
                    None => Some(output.fill_buf().await),
                }
            };
            let read = match next.await {
                None => {
                    self.flush().await;
                    flush_at = None;
                    continue;
                }
                Some(Ok(read)) if !read.is_empty() => read,
                Some(_) => break,
            };
            let end = read.iter().position(|byte| *byte == b'\n');
            let piece = &read[..end.unwrap_or(read.len())];
            let room = (MAX_LINE_BYTES + 1).saturating_sub(line.len());
            line.extend_from_slice(&piece[..piece.len().min(room)]);
            let used = piece.len() + usize::from(end.is_some());
            output.consume(used);
            if end.is_some() {
                self.add(&self.text_of(&line)).await;
                line.clear();
                flush_at.get_or_insert_with(|| Instant::now() + FLUSH_AFTER);
            }
        }
        if !line.is_empty() {
            self.add(&self.text_of(&line)).await;
        }
        self.flush().await;
    }

    /// The line without its secrets, nor its end when it was too long to be read whole.
    fn text_of(&self, line: &[u8]) -> String {
        let text = String::from_utf8_lossy(line);
        let mut redacted = redact_secrets(text.trim_end_matches('\r'), &self.secrets);
        if line.len() > MAX_LINE_BYTES {
            // A secret cut in two isn't recognised: as much as the longest one takes goes too.
            let longest = self.secrets.iter().map(|s| s.len()).max().unwrap_or(0);
            let kept = redacted.len().saturating_sub(longest);
            redacted.truncate(redacted.floor_char_boundary(kept));
            redacted.push_str(" [the end of this line was too long to be kept]");
        }
        redacted
    }
}

/// Replaces every occurrence of the secrets in `line` with `***`. Secrets that overlap or touch are hidden together: replaced
/// one after the other, the first would leave the end of the second readable. The server has the same function (`mask_values`).
fn redact_secrets(line: &str, secrets: &[&str]) -> String {
    // One mark for each byte to hide, so that what this takes doesn't depend on how many times the values overlap.
    let mut hidden = vec![false; line.len()];
    for value in secrets {
        if !value.is_empty() && line.contains(*value) {
            mark_occurrences(line.as_bytes(), value.as_bytes(), &mut hidden);
        }
    }
    let mut masked = String::with_capacity(line.len());
    let mut start = 0;
    while start < line.len() {
        let hide = hidden[start];
        let length = hidden[start..].iter().take_while(|h| **h == hide).count();
        masked.push_str(if hide {
            "***"
        } else {
            &line[start..start + length]
        });
        start += length;
    }
    masked
}

/// Marks every occurrence of `value` in `text`, those that overlap too, going through the text once (Knuth-Morris-Pratt).
fn mark_occurrences(text: &[u8], value: &[u8], marks: &mut [bool]) {
    // For each start of `value`, the longest shorter one it ends with.
    let mut fallback = vec![0; value.len()];
    let mut matched = 0;
    for at in 1..value.len() {
        while matched > 0 && value[at] != value[matched] {
            matched = fallback[matched - 1];
        }
        matched += usize::from(value[at] == value[matched]);
        fallback[at] = matched;
    }
    let mut matched = 0;
    let mut marked = 0;
    for (at, byte) in text.iter().enumerate() {
        while matched > 0 && (matched == value.len() || *byte != value[matched]) {
            matched = fallback[matched - 1];
        }
        matched += usize::from(*byte == value[matched]);
        if matched == value.len() {
            let end = at + 1;
            marks[marked.max(end - value.len())..end].fill(true);
            marked = end;
        }
    }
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

    #[test]
    fn many_overlapping_values_in_a_long_line_are_hidden_quickly() {
        let line = "a".repeat(200_000);
        let secrets: Vec<String> = (1..100).map(|length| "a".repeat(length)).collect();
        let secrets: Vec<&str> = secrets.iter().map(String::as_str).collect();

        assert_eq!(redact_secrets(&line, &secrets), "***");
    }

    #[test]
    fn a_line_cut_at_its_limit_shows_no_part_of_a_secret() {
        let client = RunnerClient::new("http://localhost".to_string(), "fgr_token".to_string());
        let log = JobLog {
            client: &client,
            job_id: Uuid::nil(),
            secrets: vec!["super-secret"],
            lines: AtomicU64::new(0),
            waiting: Mutex::default(),
        };
        let mut line = "x".repeat(MAX_LINE_BYTES - 4);
        line.push_str("super");

        let text = log.text_of(line.as_bytes());

        assert!(!text.contains("xs"), "a part of the secret is left");
        assert!(text.ends_with("[the end of this line was too long to be kept]"));
        assert_eq!(log.text_of(b"windows line\r"), "windows line");
    }
}
