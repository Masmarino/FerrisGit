//! Push mirrors: a repository publishing some of its branches and tags to another Git server, over HTTPS.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::branch::BranchInfo;
use crate::error::DomainError;
use crate::protected_branch::{check_ref_pattern, pattern_matches};
use crate::tag::TagInfo;

/// The most mirrors a repository can have: each push to it pushes again to every one.
pub const MAX_MIRRORS_PER_REPOSITORY: usize = 10;
/// The most branch patterns, and the most tag patterns, of a mirror.
pub const MAX_PATTERNS: usize = 20;
/// The longest remote address, in characters.
pub const MAX_URL_CHARS: usize = 2048;
/// The longest user name, in characters.
pub const MAX_USERNAME_CHARS: usize = 255;
/// The longest password or token, in bytes.
pub const MAX_PASSWORD_BYTES: usize = 4096;
/// The longest error kept for the last run, in characters.
pub const MAX_ERROR_CHARS: usize = 2000;

#[derive(Debug, Clone, PartialEq)]
pub struct PushMirror {
    pub id: Uuid,
    pub repository_id: Uuid,
    /// An `https://` address with no user name, password, query or fragment in it.
    pub url: String,
    pub username: Option<String>,
    /// Whether a password or token is stored. The value itself is only read back to push.
    pub has_password: bool,
    /// The branches it publishes, as patterns where `*` stands for any run of characters.
    pub branches: Vec<String>,
    /// The tags it publishes, as patterns.
    pub tags: Vec<String>,
    /// Publishes nothing on a push: only a release does, with its tag and the matching branches moved to its commit.
    pub releases_only: bool,
    /// Overwrites what the remote has. Off, a remote that has diverged makes the run fail.
    pub force_push: bool,
    pub active: bool,
    pub last_run_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    /// Why the last run failed. Cleared by the next one that succeeds.
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// What happens to the stored password when a mirror is saved.
#[derive(Debug, Clone, PartialEq)]
pub enum SecretChange {
    Keep,
    Set(String),
    Clear,
}

/// What a mirror is set to, on creation or on update.
#[derive(Debug, Clone, PartialEq)]
pub struct PushMirrorFields {
    pub url: String,
    pub username: Option<String>,
    pub password: SecretChange,
    pub branches: Vec<String>,
    pub tags: Vec<String>,
    pub releases_only: bool,
    pub force_push: bool,
    pub active: bool,
}

#[async_trait]
pub trait PushMirrorStorePort: Send + Sync {
    /// Oldest first.
    async fn list(&self, repository_id: Uuid) -> Result<Vec<PushMirror>, DomainError>;
    async fn find(&self, id: Uuid) -> Result<Option<PushMirror>, DomainError>;
    /// The password is encrypted before it is stored. `SecretChange::Keep` stores none.
    async fn create(
        &self,
        repository_id: Uuid,
        fields: PushMirrorFields,
    ) -> Result<PushMirror, DomainError>;
    /// `None` if there is no such mirror.
    async fn update(
        &self,
        id: Uuid,
        fields: PushMirrorFields,
    ) -> Result<Option<PushMirror>, DomainError>;
    /// Whether there was such a mirror.
    async fn delete(&self, id: Uuid) -> Result<bool, DomainError>;
    /// The stored password, decrypted, to push with.
    async fn password(&self, id: Uuid) -> Result<Option<String>, DomainError>;
    /// Stamps the run, and its success or the reason it failed.
    async fn record_run(
        &self,
        id: Uuid,
        at: DateTime<Utc>,
        result: Result<(), String>,
    ) -> Result<Option<PushMirror>, DomainError>;
}

/// Where a mirror pushes, with what to log in.
#[derive(Clone, PartialEq)]
pub struct MirrorTarget {
    pub url: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl std::fmt::Debug for MirrorTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MirrorTarget")
            .field("url", &self.url)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "***"))
            .finish()
    }
}

/// One ref to set on the remote: `source` is a local ref or a commit, `destination` a full remote ref name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MirroredRef {
    pub source: String,
    pub destination: String,
}

impl MirroredRef {
    /// The same name on both sides.
    pub fn same(full_name: String) -> Self {
        Self {
            source: full_name.clone(),
            destination: full_name,
        }
    }

    /// As `git push` takes it, with a leading `+` to overwrite.
    pub fn refspec(&self, force: bool) -> String {
        let plus = if force { "+" } else { "" };
        format!("{plus}{}:{}", self.source, self.destination)
    }
}

/// Pushes refs to another server. The adapter refuses an address that leads into the server's own network, on save and
/// again on each push, since a name can be pointed elsewhere in between.
#[async_trait]
pub trait PushMirrorPusherPort: Send + Sync {
    /// Why the server won't push to `url`, the end of a sentence; `Ok` when it will.
    async fn check_target(&self, url: &str) -> Result<(), String>;
    /// Sets exactly `refs` on the remote and nothing else. `Err` holds what to tell the Maintainers, the end of a
    /// sentence: a remote that has diverged, a refused login, an unreachable host.
    async fn push(
        &self,
        repository_disk_path: &str,
        target: &MirrorTarget,
        refs: &[MirroredRef],
        force: bool,
    ) -> Result<(), String>;
    /// Whether `ancestor` is `descendant` or one of the commits it comes from.
    async fn is_ancestor(
        &self,
        repository_disk_path: &str,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool, DomainError>;
}

/// Checks the form of a remote address and returns it trimmed: `https://`, a host, and no user name, password, query
/// or fragment. `allow_http` lets `http://` through too. Where it leads is the pusher's to check.
pub fn check_mirror_url(url: &str, allow_http: bool) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("a mirror needs the address of the remote repository".to_string());
    }
    if url.chars().count() > MAX_URL_CHARS {
        return Err(format!("an address is at most {MAX_URL_CHARS} characters"));
    }
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return Err("an address can't contain spaces, control characters or \\".to_string());
    }
    let lower = url.to_ascii_lowercase();
    let scheme_ok = lower.starts_with("https://") || (allow_http && lower.starts_with("http://"));
    if !scheme_ok {
        return Err("the address of a mirror starts with https://".to_string());
    }
    let rest = &url[url.find("://").map_or(0, |at| at + 3)..];
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err(
            "put the user name and password in their own fields, not in the address".to_string(),
        );
    }
    if authority.is_empty() {
        return Err("the address has no host".to_string());
    }
    if url.contains('?') || url.contains('#') {
        return Err("an address can't have a query (?) or a fragment (#)".to_string());
    }
    Ok(url.to_string())
}

/// Trims, drops duplicates and checks each pattern. `kind` is `branch` or `tag`, for the messages.
pub fn normalize_patterns(patterns: &[String], kind: &str) -> Result<Vec<String>, String> {
    let mut normalized: Vec<String> = Vec::new();
    for pattern in patterns {
        let pattern = pattern.trim();
        check_ref_pattern(pattern)
            .map_err(|reason| format!("invalid {kind} pattern '{pattern}': {reason}"))?;
        if !normalized.iter().any(|p| p == pattern) {
            normalized.push(pattern.to_string());
        }
    }
    if normalized.len() > MAX_PATTERNS {
        return Err(format!(
            "a mirror has at most {MAX_PATTERNS} {kind} patterns"
        ));
    }
    Ok(normalized)
}

/// Whether any of `patterns` covers `name`.
pub fn matches_any(patterns: &[String], name: &str) -> bool {
    patterns
        .iter()
        .any(|pattern| pattern_matches(pattern, name))
}

impl PushMirror {
    /// Whether a change to `full_ref` (`refs/heads/…` or `refs/tags/…`) is one this mirror publishes on a push.
    pub fn follows(&self, full_ref: &str) -> bool {
        if let Some(branch) = full_ref.strip_prefix("refs/heads/") {
            return matches_any(&self.branches, branch);
        }
        if let Some(tag) = full_ref.strip_prefix("refs/tags/") {
            return matches_any(&self.tags, tag);
        }
        false
    }

    /// Every branch and tag of the repository that the mirror publishes, under the same name. Nothing else: not the
    /// other branches, not the other tags.
    pub fn refs_to_push(&self, branches: &[BranchInfo], tags: &[TagInfo]) -> Vec<MirroredRef> {
        let mut refs: Vec<MirroredRef> = branches
            .iter()
            .filter(|b| matches_any(&self.branches, &b.name))
            .map(|b| MirroredRef::same(format!("refs/heads/{}", b.name)))
            .chain(
                tags.iter()
                    .filter(|t| matches_any(&self.tags, &t.name))
                    .map(|t| MirroredRef::same(format!("refs/tags/{}", t.name))),
            )
            .collect();
        refs.sort();
        refs
    }
}

/// Cuts a message to [`MAX_ERROR_CHARS`].
pub fn shorten_error(message: &str) -> String {
    let message = message.trim();
    if message.chars().count() <= MAX_ERROR_CHARS {
        return message.to_string();
    }
    let cut: String = message.chars().take(MAX_ERROR_CHARS - 1).collect();
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mirror(branches: &[&str], tags: &[&str]) -> PushMirror {
        PushMirror {
            id: Uuid::nil(),
            repository_id: Uuid::nil(),
            url: "https://example.com/a.git".to_string(),
            username: None,
            has_password: false,
            branches: branches.iter().map(|s| s.to_string()).collect(),
            tags: tags.iter().map(|s| s.to_string()).collect(),
            releases_only: false,
            force_push: false,
            active: true,
            last_run_at: None,
            last_success_at: None,
            last_error: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn branch(name: &str) -> BranchInfo {
        BranchInfo {
            name: name.to_string(),
            tip_sha: "a".repeat(40),
            is_default: name == "main",
        }
    }

    fn tag(name: &str) -> TagInfo {
        TagInfo {
            name: name.to_string(),
            target_sha: "b".repeat(40),
            object_sha: "b".repeat(40),
        }
    }

    #[test]
    fn only_the_matching_branches_and_tags_are_pushed() {
        let m = mirror(&["main", "release/*"], &["v*"]);
        let refs = m.refs_to_push(
            &[branch("main"), branch("feature"), branch("release/1.x")],
            &[tag("v1.0.0"), tag("nightly")],
        );
        let names: Vec<String> = refs.iter().map(|r| r.refspec(false)).collect();
        assert_eq!(
            names,
            vec![
                "refs/heads/main:refs/heads/main",
                "refs/heads/release/1.x:refs/heads/release/1.x",
                "refs/tags/v1.0.0:refs/tags/v1.0.0",
            ]
        );
    }

    #[test]
    fn a_forced_refspec_starts_with_a_plus() {
        let r = MirroredRef::same("refs/heads/main".to_string());
        assert_eq!(r.refspec(true), "+refs/heads/main:refs/heads/main");
    }

    #[test]
    fn a_mirror_follows_only_its_own_refs() {
        let m = mirror(&["main"], &["v*"]);
        assert!(m.follows("refs/heads/main"));
        assert!(m.follows("refs/tags/v2"));
        assert!(!m.follows("refs/heads/feature"));
        assert!(!m.follows("refs/tags/nightly"));
        assert!(!m.follows("refs/notes/commits"));
    }

    #[test]
    fn an_address_must_be_https_with_no_credentials_query_or_fragment() {
        assert_eq!(
            check_mirror_url("  https://git.example.com/team/app.git ", false).unwrap(),
            "https://git.example.com/team/app.git"
        );
        for (url, reason) in [
            ("", "needs the address"),
            ("http://git.example.com/a.git", "starts with https://"),
            ("ssh://git@example.com/a.git", "starts with https://"),
            ("git.example.com/a.git", "starts with https://"),
            ("https://bob:pw@example.com/a.git", "own fields"),
            ("https://bob@example.com/a.git", "own fields"),
            ("https://example.com/a.git?x=1", "query"),
            ("https://example.com/a.git#x", "fragment"),
            ("https:///a.git", "no host"),
            ("https://exa mple.com/a.git", "spaces"),
        ] {
            let error = check_mirror_url(url, false).unwrap_err();
            assert!(error.contains(reason), "{url}: {error}");
        }
        assert!(check_mirror_url("http://127.0.0.1:8080/a.git", true).is_ok());
    }

    #[test]
    fn patterns_are_trimmed_deduplicated_and_checked() {
        let patterns = vec![" main ".to_string(), "main".to_string(), "v*".to_string()];
        assert_eq!(
            normalize_patterns(&patterns, "branch").unwrap(),
            vec!["main", "v*"]
        );
        let error = normalize_patterns(&["refs/heads/main".to_string()], "branch").unwrap_err();
        assert!(error.contains("invalid branch pattern"), "{error}");
        let many: Vec<String> = (0..=MAX_PATTERNS).map(|i| format!("b{i}")).collect();
        assert!(
            normalize_patterns(&many, "tag")
                .unwrap_err()
                .contains("at most")
        );
    }

    #[test]
    fn the_password_never_shows_in_debug_output() {
        let target = MirrorTarget {
            url: "https://example.com/a.git".to_string(),
            username: Some("bob".to_string()),
            password: Some("s3cret".to_string()),
        };
        assert!(!format!("{target:?}").contains("s3cret"));
    }

    #[test]
    fn a_long_error_is_cut() {
        let long = "x".repeat(MAX_ERROR_CHARS + 10);
        assert_eq!(shorten_error(&long).chars().count(), MAX_ERROR_CHARS);
    }
}
