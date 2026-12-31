//! Follows the log of a job's container while it runs, so that the job's page shows the lines as they come. What it stores
//! is provisional: the whole log is read again once the Pod is over, and replaces it.

use crate::error::infra;
use crate::kubernetes::pod_spec::{CLONE_CONTAINER, JOB_CONTAINER};
use crate::kubernetes::watcher::{container_log, hide_secrets, masked_log};
use ferrisgit_application::use_cases::job_environment::JobEnvironmentSource;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{JobStorePort, MAX_LOG_BYTES};
use futures::{AsyncRead, AsyncReadExt};
use k8s_openapi::api::core::v1::Pod;
use kube::api::{Api, LogParams};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{Instant, sleep, timeout_at};
use uuid::Uuid;

/// How long lines wait for the next ones, to be stored together.
const FLUSH_AFTER: Duration = Duration::from_secs(2);
const RETRY_AFTER: Duration = Duration::from_secs(5);

pub(super) struct LogFollower {
    pub pods: Api<Pod>,
    pub jobs: Arc<dyn JobStorePort>,
    pub environments: Arc<dyn JobEnvironmentSource>,
}

/// Whether there is anything left to follow.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// The stream ended: the container stopped, or the connection did.
    StreamEnded,
    /// The log is full, or its job is gone.
    Done,
}

impl LogFollower {
    /// Returns once the container stopped. A connection that drops is opened again, from the start of the log: the store
    /// only adds what it doesn't have.
    pub async fn follow(&self, pod: &str, job_id: Uuid) {
        loop {
            match self.read(pod, job_id).await {
                Ok(Outcome::Done) => return,
                Ok(Outcome::StreamEnded) => {}
                Err(err) => {
                    tracing::debug!(error = %err, job_id = %job_id, pod, "stopped following a job's log; trying again")
                }
            }
            sleep(RETRY_AFTER).await;
            if let Ok(found) = self.pods.get_opt(pod).await
                && !found.is_some_and(|pod| job_is_running(&pod))
            {
                return;
            }
        }
    }

    async fn read(&self, pod: &str, job_id: Uuid) -> Result<Outcome, DomainError> {
        let Some(job) = self.jobs.find_without_logs(job_id).await? else {
            return Ok(Outcome::Done);
        };
        let masked = self.environments.environment(&job).await?.masked_values;
        // The clone is over before the job starts, so its log no longer changes.
        let clone = container_log(&self.pods, pod, CLONE_CONTAINER)
            .await
            .map_err(infra)?;
        let clone = masked_log(&clone.unwrap_or_default(), &masked);
        self.jobs.append_logs_at(job_id, 0, &clone).await?;

        let params = LogParams {
            container: Some(JOB_CONTAINER.to_string()),
            follow: true,
            ..Default::default()
        };
        let output = self.pods.log_stream(pod, &params).await.map_err(infra)?;
        self.forward(job_id, output, LiveLog::new(masked, clone.len()))
            .await
    }

    async fn forward(
        &self,
        job_id: Uuid,
        output: impl AsyncRead,
        mut log: LiveLog,
    ) -> Result<Outcome, DomainError> {
        let mut output = std::pin::pin!(output);
        let mut buffer = vec![0; 16 * 1024];
        let mut flush_at: Option<Instant> = None;
        loop {
            let read = output.read(&mut buffer);
            let read = match flush_at {
                Some(at) => timeout_at(at, read).await.ok(),
                None => Some(read.await),
            };
            let read = read.transpose().map_err(infra)?;
            if let Some(count) = read {
                log.pending.extend_from_slice(&buffer[..count]);
                flush_at.get_or_insert_with(|| Instant::now() + FLUSH_AFTER);
            }
            let full = log.position + log.pending.len() >= MAX_LOG_BYTES;
            // Also looked at after a read: output that never pauses would keep the deadline from being noticed.
            let late = flush_at.is_some_and(|at| at <= Instant::now());
            if late || full || read == Some(0) {
                if let Some((position, text)) = log.take_ready() {
                    self.jobs.append_logs_at(job_id, position, &text).await?;
                }
                flush_at = None;
            }
            if full {
                return Ok(Outcome::Done);
            }
            if read == Some(0) {
                return Ok(Outcome::StreamEnded);
            }
        }
    }
}

pub(super) fn job_is_running(pod: &Pod) -> bool {
    let statuses = pod
        .status
        .as_ref()
        .and_then(|status| status.container_statuses.as_deref());
    statuses.unwrap_or_default().iter().any(|container| {
        container.name == JOB_CONTAINER
            && container
                .state
                .as_ref()
                .is_some_and(|state| state.running.is_some())
    })
}

/// Cuts the output where it can be masked piece by piece, with the same result as when it is masked whole.
struct LiveLog {
    masked: Vec<String>,
    /// What wasn't given yet.
    pending: Vec<u8>,
    /// Where `pending` goes in the job's log, in bytes.
    position: usize,
}

impl LiveLog {
    fn new(masked: Vec<String>, position: usize) -> Self {
        Self {
            masked,
            pending: Vec::new(),
            position,
        }
    }

    /// The whole lines received since the last time, and where they go in the log. No token nor value of one line can be cut
    /// at the end of a line; when a value of several lines may have begun, nothing is given until its end is known.
    fn take_ready(&mut self) -> Option<(usize, String)> {
        let end = self.pending.iter().rposition(|byte| *byte == b'\n')? + 1;
        let lines = &self.pending[..end];
        if self.masked.iter().any(|value| may_go_on(lines, value)) {
            return None;
        }
        let text = hide_secrets(lines, &self.masked);
        self.pending.drain(..end);
        let position = self.position;
        self.position += text.len();
        Some((position, text))
    }
}

/// Whether `lines` end with the first lines of `value`, but not with all of it.
fn may_go_on(lines: &[u8], value: &str) -> bool {
    value
        .match_indices('\n')
        .map(|(at, _)| &value.as_bytes()[..=at])
        .any(|start| start.len() < value.len() && lines.ends_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kubernetes::job_execution_test_doubles::{FakeEnvironments, FakeJobs, running_job};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    const KEY: &str = "-----BEGIN KEY-----\nabcdefgh\n-----END KEY-----";

    /// What is stored when the output comes as these pieces, each flushed.
    fn stored(pieces: &[&[u8]], masked: &[String]) -> String {
        let mut log = LiveLog::new(masked.to_vec(), 0);
        let mut stored = String::new();
        for piece in pieces {
            log.pending.extend_from_slice(piece);
            if let Some((position, text)) = log.take_ready() {
                assert_eq!(position, stored.len());
                stored.push_str(&text);
            }
        }
        stored
    }

    #[test]
    fn wherever_the_output_is_cut_it_is_masked_as_a_whole() {
        let masked = [KEY.to_string(), "hunter2".to_string()];
        let token = format!("fgr_{}", "a1".repeat(32));
        let output =
            format!("é password hunter2\n{token}\nkey={KEY} end\n-----BEGIN KEY-----\nother\n");
        let whole = "é password ***\n***\nkey=*** end\n-----BEGIN KEY-----\nother\n";
        assert_eq!(hide_secrets(output.as_bytes(), &masked), whole);
        let output = output.as_bytes();
        for first in 0..output.len() {
            for second in first..output.len() {
                let pieces = [&output[..first], &output[first..second], &output[second..]];
                assert_eq!(stored(&pieces, &masked), whole, "cut at {first}, {second}");
            }
        }
    }

    #[test]
    fn a_line_that_is_not_over_and_a_value_that_may_go_on_wait() {
        let masked = [KEY.to_string()];
        assert_eq!(stored(&[b"one\ntw"], &masked), "one\n");
        assert_eq!(stored(&[b"one\n-----BEGIN KEY-----\n"], &masked), "");
    }

    fn follower(pods: Api<Pod>, jobs: Arc<FakeJobs>) -> LogFollower {
        LogFollower {
            pods,
            jobs,
            environments: Arc::new(FakeEnvironments {
                masked_values: vec!["hunter2".to_string()],
                ..Default::default()
            }),
        }
    }

    /// A Kubernetes API with one Pod, whose job prints a line, then another one once `go_on` is notified, and stops.
    async fn cluster(go_on: Arc<Notify>) -> Api<Pod> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let go_on = go_on.clone();
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut reader = BufReader::new(&mut socket);
                    while !request.ends_with(b"\r\n\r\n") {
                        if reader.read_until(b'\n', &mut request).await.unwrap() == 0 {
                            return;
                        }
                    }
                    let request = String::from_utf8(request).unwrap();
                    let path = request.split(' ').nth(1).unwrap();
                    let start = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";
                    if !path.contains("/log?") {
                        let gone = r#"{"kind":"Status","apiVersion":"v1","status":"Failure","reason":"NotFound","code":404}"#;
                        let answer = format!(
                            "HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{gone}",
                            gone.len()
                        );
                        socket.write_all(answer.as_bytes()).await.unwrap();
                    } else if path.contains("follow=true") {
                        socket.write_all(start.as_bytes()).await.unwrap();
                        socket.write_all(b"password hunter2\n").await.unwrap();
                        go_on.notified().await;
                        socket.write_all(b"last\n").await.unwrap();
                    } else {
                        let clone = format!("{start}cloned\n");
                        socket.write_all(clone.as_bytes()).await.unwrap();
                    }
                });
            }
        });
        let config = kube::Config::new(format!("http://{address}").parse().unwrap());
        Api::namespaced(kube::Client::try_from(config).unwrap(), "jobs")
    }

    #[tokio::test]
    async fn lines_are_stored_while_the_job_runs_and_never_twice() {
        let job = running_job();
        let jobs = Arc::new(FakeJobs::default());
        jobs.0.lock().unwrap().push(job.clone());
        let go_on = Arc::new(Notify::new());
        let pods = cluster(go_on.clone()).await;
        // Two servers follow the same job.
        let followers = [
            follower(pods.clone(), jobs.clone()),
            follower(pods, jobs.clone()),
        ];
        let logs = || jobs.0.lock().unwrap()[0].logs.clone();
        let following =
            futures::future::join_all(followers.iter().map(|f| f.follow("pod", job.id)));
        let watching = async {
            while !logs().contains("password") {
                sleep(Duration::from_millis(50)).await;
            }
            sleep(FLUSH_AFTER).await;
            assert_eq!(logs(), "cloned\npassword ***\n");
            go_on.notify_waiters();
        };
        tokio::time::timeout(
            Duration::from_secs(30),
            futures::future::join(following, watching),
        )
        .await
        .expect("the followers stop once the Pod is gone");
        assert_eq!(logs(), "cloned\npassword ***\nlast\n");
    }
}
