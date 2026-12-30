use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::Executor;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimedJob {
    pub id: Uuid,
    pub stage: String,
    pub name: String,
    /// `None` for a job that runs directly on the machine.
    #[serde(default)]
    pub image: Option<String>,
    pub script: Vec<String>,
    pub variables: BTreeMap<String, String>,
    pub repository_owner: String,
    pub repository_name: String,
    pub commit_sha: String,
    pub ci_variables: BTreeMap<String, String>,
    #[serde(default)]
    pub masked_values: Vec<String>,
    /// The Docker daemon to start beside the job, when the server gives jobs Docker.
    #[serde(default)]
    pub docker_image: Option<String>,
    /// What to upload once the script is over.
    #[serde(default)]
    pub artifacts: Option<ClaimedArtifacts>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimedArtifacts {
    pub paths: Vec<String>,
    /// `on_success`, `on_failure` or `always`.
    pub when: String,
}

impl ClaimedArtifacts {
    /// Whether a job that ended this way uploads. A value this runner doesn't know uploads on success.
    pub fn applies(&self, succeeded: bool) -> bool {
        match self.when.as_str() {
            "always" => true,
            "on_failure" => !succeeded,
            _ => succeeded,
        }
    }
}

/// A canceled job reports a failure, which the server ignores: it already knows how the job ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobResultStatus {
    Success,
    Failed,
}

pub struct RunnerClient {
    http: reqwest::Client,
    pub server_url: String,
    pub token: String,
}

impl RunnerClient {
    pub fn new(server_url: String, token: String) -> Self {
        Self {
            http: reqwest::Client::new(),
            server_url,
            token,
        }
    }

    pub async fn claim_job(
        &self,
        tags: &[String],
        executor: Executor,
    ) -> Result<Option<ClaimedJob>, reqwest::Error> {
        let response = self
            .http
            .post(format!("{}/api/runner/jobs/claim", self.server_url))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "tags": tags, "executor": executor.as_str() }))
            .send()
            .await?;
        if response.status() == reqwest::StatusCode::NO_CONTENT {
            return Ok(None);
        }
        Ok(Some(response.error_for_status()?.json().await?))
    }

    /// Whether the server still wants the job to run. Not once it is canceled, nor once the runner is revoked or the
    /// repository deleted. An error is no answer: the job goes on.
    pub async fn wants(&self, job_id: Uuid) -> Result<bool, reqwest::Error> {
        let response = self
            .http
            .get(format!("{}/api/runner/jobs/{job_id}", self.server_url))
            .bearer_auth(&self.token)
            .send()
            .await?;
        if matches!(
            response.status(),
            reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::NOT_FOUND
        ) {
            return Ok(false);
        }
        let job: serde_json::Value = response.error_for_status()?.json().await?;
        Ok(job["status"] == "running")
    }

    pub async fn append_logs(&self, job_id: Uuid, chunk: &str) -> Result<(), reqwest::Error> {
        self.http
            .post(format!("{}/api/runner/jobs/{job_id}/logs", self.server_url))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "chunk": chunk }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    /// Sends the `.tar.gz` at `archive`. Says why when the server refuses it.
    pub async fn upload_artifacts(
        &self,
        job_id: Uuid,
        archive: &std::path::Path,
    ) -> Result<(), String> {
        let file = tokio::fs::File::open(archive)
            .await
            .map_err(|e| e.to_string())?;
        let response = self
            .http
            .post(format!(
                "{}/api/runner/jobs/{job_id}/artifacts",
                self.server_url
            ))
            .bearer_auth(&self.token)
            .header(reqwest::header::CONTENT_TYPE, "application/gzip")
            .body(reqwest::Body::from(file))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if response.status().is_success() {
            return Ok(());
        }
        let status = response.status();
        let reason = response
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|body| body["error"].as_str().map(str::to_string))
            .unwrap_or_else(|| status.to_string());
        Err(reason)
    }

    pub async fn report_result(
        &self,
        job_id: Uuid,
        status: JobResultStatus,
    ) -> Result<(), reqwest::Error> {
        self.http
            .post(format!(
                "{}/api/runner/jobs/{job_id}/result",
                self.server_url
            ))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "status": status }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }
}

/// Clone URL with the runner token as Basic Auth, which the smart-HTTP route accepts like a user token. The username is
/// never checked. `git clone` writes the URL into `.git/config`, so `executor::strip_git_metadata` deletes `.git`
/// before the container starts.
/// Without credentials: they are in `git_credentials`.
pub fn build_clone_url(server_url: &str, owner: &str, repo: &str) -> String {
    format!("{}/{owner}/{repo}.git", server_url.trim_end_matches('/'))
}

/// The runner's token for `git`, as a header sent to `server_url` only. In its environment: the other users of the
/// machine can read a command line, and `git clone` writes the credentials of its URL to the job's folder.
pub fn git_credentials(server_url: &str, token: &str) -> [(String, String); 3] {
    let credentials = base64(format!("runner:{token}").as_bytes());
    [
        ("GIT_CONFIG_COUNT".to_string(), "1".to_string()),
        (
            "GIT_CONFIG_KEY_0".to_string(),
            format!("http.{}/.extraHeader", server_url.trim_end_matches('/')),
        ),
        (
            "GIT_CONFIG_VALUE_0".to_string(),
            format!("Authorization: Basic {credentials}"),
        ),
    ]
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let group = (u32::from(chunk[0]) << 16)
            | (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        for at in 0..4 {
            if at <= chunk.len() {
                text.push(char::from(ALPHABET[(group >> (18 - 6 * at)) as usize & 63]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_goes_to_the_server_in_a_header_and_not_in_the_url() {
        for server in ["https://ci.example.com", "https://ci.example.com/"] {
            assert_eq!(
                build_clone_url(server, "florian", "hello"),
                "https://ci.example.com/florian/hello.git"
            );
            let [count, key, value] = git_credentials(server, "fgr_abc123");
            assert_eq!(count.1, "1");
            assert_eq!(key.1, "http.https://ci.example.com/.extraHeader");
            assert_eq!(value.1, "Authorization: Basic cnVubmVyOmZncl9hYmMxMjM=");
        }
    }

    #[test]
    fn base64_pads_what_is_left() {
        for (plain, encoded) in [("", ""), ("a", "YQ=="), ("ab", "YWI="), ("abc", "YWJj")] {
            assert_eq!(base64(plain.as_bytes()), encoded);
        }
    }
}
