//! Push mirrors with the `git` binary, over HTTPS only, to a host checked against the server's own network.
//!
//! The host is resolved and checked here, then pinned with `http.curloptResolve`, so git connects to the address that
//! was checked: a name re-pointed at an internal address in between (DNS rebinding) changes nothing. Redirects are
//! refused, for the same reason and so that the credentials never reach another host. The credentials go in an
//! `Authorization` header through the environment, never on the command line, where other processes could read them.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::push_mirror::{
    MirrorTarget, MirroredRef, PushMirrorPusherPort, shorten_error,
};
use ferrisgit_domain::webhook::is_disallowed_webhook_target;
use reqwest::Url;
use tokio::process::Command;

use crate::git_cli;

/// How long one push may take before it is given up.
const PUSH_TIMEOUT: Duration = Duration::from_secs(300);

pub struct GitPushMirrorPusher {
    storage_root: PathBuf,
    /// Lets `http://` and the server's own network through: for tests, which push to a server on `127.0.0.1`.
    allow_local_targets: bool,
}

impl GitPushMirrorPusher {
    pub fn new(storage_root: PathBuf) -> Self {
        Self {
            storage_root,
            allow_local_targets: false,
        }
    }

    /// Pushes over `http://` and to any address, loopback and private ones included. Only for tests.
    pub fn allowing_local_targets(storage_root: PathBuf) -> Self {
        Self {
            storage_root,
            allow_local_targets: true,
        }
    }

    /// The host of `url`, its port, and the address git must connect to.
    async fn resolve(&self, url: &str) -> Result<(String, u16, IpAddr), String> {
        let parsed = Url::parse(url).map_err(|e| format!("the address can't be read: {e}"))?;
        match parsed.scheme() {
            "https" => {}
            "http" if self.allow_local_targets => {}
            _ => return Err("the address of a mirror starts with https://".to_string()),
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(
                "put the user name and password in their own fields, not in the address"
                    .to_string(),
            );
        }
        let host = parsed
            .host_str()
            .ok_or_else(|| "the address has no host".to_string())?
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        let port = parsed.port_or_known_default().unwrap_or(443);
        let addresses: Vec<IpAddr> = match host.parse::<IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => tokio::net::lookup_host((host.as_str(), port))
                .await
                .map_err(|e| format!("the host '{host}' can't be found: {e}"))?
                .map(|addr: SocketAddr| addr.ip())
                .collect(),
        };
        let Some(first) = addresses.first().copied() else {
            return Err(format!("the host '{host}' can't be found"));
        };
        if !self.allow_local_targets
            && let Some(ip) = addresses
                .iter()
                .find(|ip| is_disallowed_webhook_target(**ip))
        {
            // The address is for the server's log: whoever manages the mirror has no reason to map this network.
            tracing::warn!(%host, address = %ip, "a push mirror was refused: its host is in the server's own network");
            return Err(format!(
                "the host '{host}' is in the server's own network: a mirror can't push there"
            ));
        }
        Ok((host, port, first))
    }
}

/// `user:password` in base64, for a Basic `Authorization` header.
fn basic_credentials(username: &str, password: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let input = format!("{username}:{password}");
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// What `git push --porcelain` said about the refs it couldn't set, as one sentence end.
fn refused_refs(stdout: &str) -> Option<String> {
    let refused: Vec<String> = stdout
        .lines()
        .filter(|line| line.starts_with('!'))
        .filter_map(|line| {
            let mut fields = line.split('\t');
            fields.next();
            let refspec = fields.next()?;
            let summary = fields.next().unwrap_or_default();
            let destination = refspec.rsplit(':').next().unwrap_or(refspec);
            let name = destination
                .strip_prefix("refs/heads/")
                .or_else(|| destination.strip_prefix("refs/tags/"))
                .unwrap_or(destination);
            let diverged = [
                "non-fast-forward",
                "fetch first",
                "already exists",
                "stale info",
            ]
            .iter()
            .any(|reason| summary.contains(reason));
            Some(if diverged {
                format!("{name} (the remote has diverged: {})", summary.trim())
            } else {
                format!("{name} ({})", summary.trim())
            })
        })
        .collect();
    (!refused.is_empty()).then(|| format!("the remote refused {}", refused.join(", ")))
}

/// The last lines of git's error output that say something, without its progress noise.
fn last_words(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("hint:") && !line.starts_with("To "))
        .collect();
    let start = lines.len().saturating_sub(3);
    lines[start..].join(" ")
}

#[async_trait]
impl PushMirrorPusherPort for GitPushMirrorPusher {
    async fn check_target(&self, url: &str) -> Result<(), String> {
        self.resolve(url).await.map(|_| ())
    }

    async fn push(
        &self,
        repository_disk_path: &str,
        target: &MirrorTarget,
        refs: &[MirroredRef],
        force: bool,
    ) -> Result<(), String> {
        if refs.is_empty() {
            return Ok(());
        }
        let (host, port, ip) = self.resolve(&target.url).await?;
        let pinned = match ip {
            IpAddr::V4(v4) => format!("{host}:{port}:{v4}"),
            IpAddr::V6(v6) => format!("{host}:{port}:[{v6}]"),
        };
        let mut config: Vec<(&str, String)> = vec![
            ("http.curloptResolve", pinned),
            ("http.followRedirects", "false".to_string()),
            // No credential helper of the server's account answers in place of the mirror's own credentials.
            ("credential.helper", String::new()),
            ("push.followTags", "false".to_string()),
            ("push.gpgSign", "false".to_string()),
            ("pack.threads", "2".to_string()),
            ("pack.windowMemory", "256m".to_string()),
            // Gives up on a remote that stops answering, rather than holding the mirror's turn.
            ("http.lowSpeedLimit", "1000".to_string()),
            ("http.lowSpeedTime", "60".to_string()),
        ];
        if target.username.is_some() || target.password.is_some() {
            let credentials = basic_credentials(
                target.username.as_deref().unwrap_or(""),
                target.password.as_deref().unwrap_or(""),
            );
            config.push((
                "http.extraHeader",
                format!("Authorization: Basic {credentials}"),
            ));
        }

        let mut command = Command::new("git");
        command
            .args(["push", "--porcelain", "--no-verify", &target.url])
            .args(refs.iter().map(|r| r.refspec(force)))
            .current_dir(self.storage_root.join(repository_disk_path))
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS", "")
            .env(
                "GIT_ALLOW_PROTOCOL",
                if self.allow_local_targets {
                    "http:https"
                } else {
                    "https"
                },
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_COUNT", config.len().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for (index, (key, value)) in config.iter().enumerate() {
            command
                .env(format!("GIT_CONFIG_KEY_{index}"), key)
                .env(format!("GIT_CONFIG_VALUE_{index}"), value);
        }

        git_cli::limit_memory(&mut command, git_cli::MAX_TRANSFER_MEMORY_BYTES);

        let child = command
            .spawn()
            .map_err(|e| format!("git could not be started: {e}"))?;
        let output = match tokio::time::timeout(PUSH_TIMEOUT, child.wait_with_output()).await {
            Ok(Ok(output)) => output,
            Ok(Err(e)) => return Err(format!("git failed: {e}")),
            Err(_) => {
                return Err(format!(
                    "the push took more than {} minutes and was stopped",
                    PUSH_TIMEOUT.as_secs() / 60
                ));
            }
        };
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Some(refused) = refused_refs(&stdout) {
            return Err(shorten_error(&refused));
        }
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = last_words(&stderr);
        Err(shorten_error(&if reason.is_empty() {
            "the push failed".to_string()
        } else {
            format!("the push failed: {reason}")
        }))
    }

    async fn is_ancestor(
        &self,
        repository_disk_path: &str,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool, DomainError> {
        let output = git_cli::run(
            &self.storage_root.join(repository_disk_path),
            &["merge-base", "--is-ancestor", ancestor, descendant],
            &[],
            None,
        )
        .await?;
        match output.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(DomainError::Infrastructure(format!(
                "git merge-base failed: {}",
                output.stderr.trim()
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_encoded_as_base64() {
        assert_eq!(
            basic_credentials("Aladdin", "open sesame"),
            "QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
        );
        assert_eq!(basic_credentials("a", ""), "YTo=");
        assert_eq!(basic_credentials("ab", "c"), "YWI6Yw==");
    }

    #[test]
    fn a_refused_ref_says_that_the_remote_has_diverged() {
        let stdout = "To https://example.com/a.git\n\
                      =\trefs/tags/v1:refs/tags/v1\t[up to date]\n\
                      !\trefs/heads/main:refs/heads/main\t[rejected] (non-fast-forward)\n\
                      Done\n";
        let message = refused_refs(stdout).unwrap();
        assert!(
            message.starts_with("the remote refused main (the remote has diverged"),
            "{message}"
        );
        assert!(
            refused_refs("To x\n*\trefs/heads/main:refs/heads/main\t[new branch]\nDone\n")
                .is_none()
        );
    }

    #[tokio::test]
    async fn an_address_in_the_servers_own_network_is_refused() {
        let pusher = GitPushMirrorPusher::new(PathBuf::new());
        for url in [
            "https://127.0.0.1/a.git",
            "https://10.1.2.3/a.git",
            "https://169.254.169.254/latest",
            "https://[::1]/a.git",
            "https://localhost/a.git",
        ] {
            let error = pusher.check_target(url).await.unwrap_err();
            assert!(
                error.contains("own network") || error.contains("can't be found"),
                "{url}: {error}"
            );
        }
        let error = pusher
            .check_target("http://93.184.215.14/a.git")
            .await
            .unwrap_err();
        assert!(error.contains("https://"), "{error}");
        assert!(
            pusher
                .check_target("https://93.184.215.14/a.git")
                .await
                .is_ok()
        );
        let local = GitPushMirrorPusher::allowing_local_targets(PathBuf::new());
        assert!(
            local
                .check_target("http://127.0.0.1:8080/a.git")
                .await
                .is_ok()
        );
    }
}
