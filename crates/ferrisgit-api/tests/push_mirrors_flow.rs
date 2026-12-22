//! Push mirrors: a repository publishing some of its branches and tags to another Git server. Here the remote is a
//! second repository of the same server, reached over http on 127.0.0.1, which only a test pusher allows.

mod common;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::USER_PASSWORD;
use common::git::{commit_file, git};
use common::http::{
    add_collaborator, create_user, delete, get, get_json, login, mint_api_token, patch, post,
    post_json, put,
};
use ferrisgit_infrastructure::git_push_mirror::GitPushMirrorPusher;
use serde_json::{Value, json};
use sqlx::PgPool;

struct World {
    addr: SocketAddr,
    client: reqwest::Client,
    admin: String,
    token: String,
    source_id: String,
    target_id: String,
    /// A clone of the source repository, to push from.
    work: PathBuf,
    _parent: tempfile::TempDir,
    _app: common::App,
}

impl World {
    /// Two repositories of `admin`: `source`, cloned in `work` with one commit on `main` not pushed yet, and an empty
    /// `target`.
    async fn start(pool: PgPool, local_targets: bool) -> Self {
        let app = common::spawn_app_with(pool, common::Options::default(), |state| {
            if local_targets {
                state.push_mirror_pusher = Arc::new(GitPushMirrorPusher::allowing_local_targets(
                    std::path::PathBuf::from(&state.config.storage_root),
                ));
            }
        })
        .await;
        let addr = app.addr;
        let client = reqwest::Client::new();
        let admin = login(&client, addr, "admin", "adminpassword123").await;
        let mut ids = Vec::new();
        for name in ["source", "target"] {
            let repo: Value = post_json(
                &client,
                addr,
                &admin,
                "/repositories",
                &json!({ "name": name, "visibility": "private" }),
            )
            .await;
            ids.push(repo["id"].as_str().unwrap().to_string());
        }
        let token = mint_api_token(&client, addr, &admin, "mirror").await;
        let parent = tempfile::tempdir().unwrap();
        let url = format!("http://admin:{token}@{addr}/admin/source.git");
        git(&["clone", "-q", &url, "work"], parent.path()).await;
        let work = parent.path().join("work");
        git(&["symbolic-ref", "HEAD", "refs/heads/main"], &work).await;
        commit_file(&work, "README.md", "one", "one").await;
        Self {
            addr,
            client,
            admin,
            token,
            target_id: ids.pop().unwrap(),
            source_id: ids.pop().unwrap(),
            work,
            _parent: parent,
            _app: app,
        }
    }

    fn route(&self, rest: &str) -> String {
        format!("/repositories/{}/{rest}", self.source_id)
    }

    fn target_url(&self) -> String {
        format!("http://{}/admin/target.git", self.addr)
    }

    async fn push(&self, refspec: &str) {
        git(&["push", "-q", "origin", refspec], &self.work).await;
    }

    async fn head(&self) -> String {
        git(&["rev-parse", "HEAD"], &self.work).await
    }

    /// The refs of the target repository, by full name.
    async fn target_refs(&self) -> BTreeMap<String, String> {
        let url = format!("http://admin:{}@{}/admin/target.git", self.token, self.addr);
        let listed = git(&["ls-remote", &url], &self.work).await;
        listed
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .filter(|(_, name)| *name != "HEAD")
            .map(|(sha, name)| (name.to_string(), sha.to_string()))
            .collect()
    }

    async fn create_mirror(&self, body: Value) -> Value {
        let response = post(
            &self.client,
            self.addr,
            &self.admin,
            &self.route("push-mirrors"),
            &body,
        )
        .await;
        assert_eq!(response.status(), 201, "{}", response.text().await.unwrap());
        response.json().await.unwrap()
    }

    fn mirror_body(&self, extra: Value) -> Value {
        let mut body = json!({
            "url": self.target_url(),
            "username": "admin",
            "password": self.token,
            "branches": ["main"],
            "tags": ["v*"],
        });
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        body
    }

    async fn mirror(&self, id: &str) -> Value {
        let mirrors = get_json(
            &self.client,
            self.addr,
            &self.admin,
            &self.route("push-mirrors"),
        )
        .await;
        mirrors
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .cloned()
            .unwrap()
    }

    /// Waits for the mirror to have run more than `runs_before` says, and returns it.
    async fn wait_for_run(&self, id: &str, after: &Value) -> Value {
        let after = after.clone();
        common::poll_until(
            || async {
                let mirror = self.mirror(id).await;
                (mirror["lastRunAt"] != Value::Null && mirror["lastRunAt"] != after)
                    .then_some(mirror)
            },
            Duration::from_secs(30),
            "the mirror to run",
        )
        .await
    }

    async fn release(&self, tag: &str, commit: &str, draft: bool) {
        let response = post(
            &self.client,
            self.addr,
            &self.admin,
            &self.route("releases"),
            &json!({ "tagName": tag, "targetCommitSha": commit, "title": tag, "draft": draft }),
        )
        .await;
        assert!(
            response.status().is_success(),
            "{}",
            response.text().await.unwrap()
        );
    }

    async fn sync(&self, id: &str) -> Value {
        let response = post(
            &self.client,
            self.addr,
            &self.admin,
            &self.route(&format!("push-mirrors/{id}/sync")),
            &json!({}),
        )
        .await;
        assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());
        response.json().await.unwrap()
    }
}

/// Asserts a refusal whose message contains `message`.
async fn refused(response: reqwest::Response, status: u16, message: &str) {
    assert_eq!(response.status().as_u16(), status);
    let body: Value = response.json().await.unwrap();
    let error = body["error"].as_str().unwrap_or_default();
    assert!(error.contains(message), "expected '{message}' in '{error}'");
}

#[sqlx::test(migrations = "../../migrations")]
async fn publishing_a_release_updates_main_and_its_tag_on_the_remote_and_nothing_else(
    pool: PgPool,
) {
    let w = World::start(pool, true).await;
    w.push("main").await;
    git(&["checkout", "-q", "-b", "feature"], &w.work).await;
    commit_file(&w.work, "feature.txt", "wip", "wip").await;
    w.push("feature").await;
    git(&["checkout", "-q", "main"], &w.work).await;
    let one = w.head().await;

    let mirror = w.create_mirror(w.mirror_body(json!({}))).await;
    let id = mirror["id"].as_str().unwrap().to_string();
    assert_eq!(mirror["hasPassword"], true);
    assert_eq!(mirror["username"], "admin");
    assert!(mirror.get("password").is_none());
    assert!(
        !mirror.to_string().contains(&w.token),
        "the password is never sent back"
    );
    assert_eq!(mirror["lastRunAt"], Value::Null);

    w.release("v1.0.0", &one, false).await;
    let ran = w.wait_for_run(&id, &Value::Null).await;
    assert_eq!(ran["lastError"], Value::Null, "{ran}");
    assert_eq!(ran["lastSuccessAt"], ran["lastRunAt"]);
    let refs = w.target_refs().await;
    assert_eq!(refs.get("refs/heads/main"), Some(&one));
    assert_eq!(refs.get("refs/tags/v1.0.0"), Some(&one));
    assert_eq!(
        refs.len(),
        2,
        "no other branch nor tag reaches the remote: {refs:?}"
    );

    // A push to main follows; a tag and a branch the mirror doesn't follow stay here.
    commit_file(&w.work, "README.md", "two", "two").await;
    let two = w.head().await;
    w.push("main").await;
    let ran = w.wait_for_run(&id, &ran["lastRunAt"]).await;
    assert_eq!(ran["lastError"], Value::Null, "{ran}");
    assert_eq!(w.target_refs().await.get("refs/heads/main"), Some(&two));

    git(&["tag", "nightly"], &w.work).await;
    w.push("nightly").await;
    w.push("main:other").await;
    let synced = w.sync(&id).await;
    assert_eq!(synced["lastError"], Value::Null, "{synced}");
    let refs = w.target_refs().await;
    assert!(!refs.contains_key("refs/tags/nightly"), "{refs:?}");
    assert!(!refs.contains_key("refs/heads/other"), "{refs:?}");
    assert!(!refs.contains_key("refs/heads/feature"), "{refs:?}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_remote_that_has_diverged_fails_the_mirror_and_tells_the_maintainers(pool: PgPool) {
    let w = World::start(pool, true).await;
    w.push("main").await;
    let ours = w.head().await;
    // The remote has a main of its own.
    let theirs_dir = tempfile::tempdir().unwrap();
    let url = format!("http://admin:{}@{}/admin/target.git", w.token, w.addr);
    git(&["init", "-q", "-b", "main"], theirs_dir.path()).await;
    commit_file(theirs_dir.path(), "OTHER.md", "theirs", "theirs").await;
    git(&["push", "-q", &url, "main"], theirs_dir.path()).await;
    let theirs = git(&["rev-parse", "HEAD"], theirs_dir.path()).await;

    create_user(&w.client, w.addr, &w.admin, "carol").await;
    create_user(&w.client, w.addr, &w.admin, "bob").await;
    add_collaborator(
        &w.client,
        w.addr,
        &w.admin,
        &w.source_id,
        "carol",
        "maintainer",
    )
    .await;
    add_collaborator(
        &w.client,
        w.addr,
        &w.admin,
        &w.source_id,
        "bob",
        "contributor",
    )
    .await;
    let carol = login(&w.client, w.addr, "carol", USER_PASSWORD).await;
    let bob = login(&w.client, w.addr, "bob", USER_PASSWORD).await;

    let mirror = w.create_mirror(w.mirror_body(json!({ "tags": [] }))).await;
    let id = mirror["id"].as_str().unwrap().to_string();
    let failed = w.sync(&id).await;
    let error = failed["lastError"].as_str().unwrap();
    assert!(
        error.contains("main") && error.contains("diverged"),
        "{error}"
    );
    assert_eq!(failed["lastSuccessAt"], Value::Null);
    assert_eq!(w.target_refs().await.get("refs/heads/main"), Some(&theirs));

    let failures = |token: String| {
        let (client, addr) = (w.client.clone(), w.addr);
        async move {
            let listed: Value = get(&client, addr, &token, "/notifications")
                .await
                .json()
                .await
                .unwrap();
            listed
                .as_array()
                .unwrap()
                .iter()
                .filter(|n| n["kind"] == "push_mirror_failed")
                .count()
        }
    };
    assert_eq!(failures(w.admin.clone()).await, 1);
    assert_eq!(failures(carol.clone()).await, 1);
    assert_eq!(failures(bob.clone()).await, 0, "only Maintainers are told");

    // Failing again tells nobody again.
    w.sync(&id).await;
    assert_eq!(failures(carol.clone()).await, 1);

    // Forcing overwrites the remote. The password stays, since the address doesn't change.
    let forced = put(
        &w.client,
        w.addr,
        &w.admin,
        &w.route(&format!("push-mirrors/{id}")),
        &json!({ "url": w.target_url(), "username": "admin", "branches": ["main"], "forcePush": true }),
    )
    .await;
    assert_eq!(forced.status(), 200, "{}", forced.text().await.unwrap());
    let synced = w.sync(&id).await;
    assert_eq!(synced["lastError"], Value::Null, "{synced}");
    assert_eq!(w.target_refs().await.get("refs/heads/main"), Some(&ours));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_mirror_of_releases_only_publishes_the_commits_of_its_releases(pool: PgPool) {
    let w = World::start(pool, true).await;
    let one = w.head().await;
    commit_file(&w.work, "README.md", "two", "two").await;
    let two = w.head().await;
    w.push("main").await;

    let mirror = w
        .create_mirror(w.mirror_body(json!({ "releasesOnly": true })))
        .await;
    let id = mirror["id"].as_str().unwrap().to_string();
    let response = post(
        &w.client,
        w.addr,
        &w.admin,
        &w.route(&format!("push-mirrors/{id}/sync")),
        &json!({}),
    )
    .await;
    refused(response, 400, "no published release yet").await;

    // The release is on the first commit, though main has moved on: the remote's main stops at the release.
    w.release("v1.0.0", &one, false).await;
    let ran = w.wait_for_run(&id, &Value::Null).await;
    assert_eq!(ran["lastError"], Value::Null, "{ran}");
    let refs = w.target_refs().await;
    assert_eq!(refs.get("refs/heads/main"), Some(&one));
    assert_eq!(refs.get("refs/tags/v1.0.0"), Some(&one));

    // A push publishes nothing, nor does a draft until it is published.
    commit_file(&w.work, "README.md", "three", "three").await;
    w.push("main").await;
    w.release("v2.0.0", &two, true).await;
    let synced = w.sync(&id).await;
    assert_eq!(synced["lastError"], Value::Null, "{synced}");
    let refs = w.target_refs().await;
    assert_eq!(refs.get("refs/heads/main"), Some(&one), "{refs:?}");
    assert!(!refs.contains_key("refs/tags/v2.0.0"), "{refs:?}");

    let published = patch(
        &w.client,
        w.addr,
        &w.admin,
        &w.route("releases/v2.0.0"),
        &json!({ "draft": false }),
    )
    .await;
    assert_eq!(published.status(), 200);
    w.wait_for_run(&id, &synced["lastRunAt"]).await;
    let refs = w.target_refs().await;
    assert_eq!(refs.get("refs/heads/main"), Some(&two));
    assert_eq!(refs.get("refs/tags/v2.0.0"), Some(&two));
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_a_mirror_may_not_be(pool: PgPool) {
    // The pusher a real server has: https only, and nothing in its own network.
    let w = World::start(pool, false).await;
    let public = "https://93.184.215.14/team/app.git";
    for (body, message) in [
        (
            json!({ "url": "http://93.184.215.14/a.git", "branches": ["main"] }),
            "starts with https://",
        ),
        (
            json!({ "url": "https://127.0.0.1/a.git", "branches": ["main"] }),
            "own network",
        ),
        (
            json!({ "url": "https://10.0.0.5/a.git", "branches": ["main"] }),
            "own network",
        ),
        (
            json!({ "url": "https://169.254.169.254/a.git", "branches": ["main"] }),
            "own network",
        ),
        (
            json!({ "url": "https://bob:pw@93.184.215.14/a.git", "branches": ["main"] }),
            "own fields",
        ),
        (
            json!({ "url": public }),
            "at least one branch or tag pattern",
        ),
        (
            json!({ "url": public, "branches": ["main"], "releasesOnly": true }),
            "needs a tag pattern",
        ),
        (
            json!({ "url": public, "branches": ["refs/heads/main"] }),
            "invalid branch pattern",
        ),
        (
            json!({ "url": public, "branches": ["main"], "username": "a:b" }),
            "can't contain :",
        ),
    ] {
        let response = post(&w.client, w.addr, &w.admin, &w.route("push-mirrors"), &body).await;
        refused(response, 400, message).await;
    }

    let mirror = w
        .create_mirror(
            json!({ "url": public, "username": "bot", "password": "s3cret", "branches": ["main"] }),
        )
        .await;
    let id = mirror["id"].as_str().unwrap().to_string();
    let listed = get(&w.client, w.addr, &w.admin, &w.route("push-mirrors"))
        .await
        .text()
        .await
        .unwrap();
    assert!(!listed.contains("s3cret"), "{listed}");

    // The stored password only goes to the address it was given for.
    let elsewhere =
        json!({ "url": "https://93.184.215.15/a.git", "username": "bot", "branches": ["main"] });
    let path = w.route(&format!("push-mirrors/{id}"));
    let response = put(&w.client, w.addr, &w.admin, &path, &elsewhere).await;
    refused(response, 400, "give the password again").await;
    let mut with_password = elsewhere.clone();
    with_password["password"] = json!("n3w");
    assert_eq!(
        put(&w.client, w.addr, &w.admin, &path, &with_password)
            .await
            .status(),
        200
    );
    let cleared = put(
        &w.client,
        w.addr,
        &w.admin,
        &path,
        &json!({ "url": "https://93.184.215.15/a.git", "branches": ["main"], "password": "" }),
    )
    .await;
    let cleared: Value = cleared.json().await.unwrap();
    assert_eq!(cleared["hasPassword"], false);
    assert_eq!(cleared["username"], Value::Null);

    // A paused mirror pushes nothing, not even by hand.
    let paused =
        json!({ "url": "https://93.184.215.15/a.git", "branches": ["main"], "active": false });
    assert_eq!(
        put(&w.client, w.addr, &w.admin, &path, &paused)
            .await
            .status(),
        200
    );
    let sync = post(
        &w.client,
        w.addr,
        &w.admin,
        &format!("{path}/sync"),
        &json!({}),
    )
    .await;
    refused(sync, 400, "this mirror is paused").await;

    // Only Maintainers see or change mirrors: to others, the route answers as if the repository weren't there.
    create_user(&w.client, w.addr, &w.admin, "bob").await;
    add_collaborator(
        &w.client,
        w.addr,
        &w.admin,
        &w.source_id,
        "bob",
        "contributor",
    )
    .await;
    let bob = login(&w.client, w.addr, "bob", USER_PASSWORD).await;
    assert_eq!(
        get(&w.client, w.addr, &bob, &w.route("push-mirrors"))
            .await
            .status(),
        404
    );
    let sync = post(&w.client, w.addr, &bob, &format!("{path}/sync"), &json!({})).await;
    assert_eq!(sync.status(), 404);
    assert_eq!(delete(&w.client, w.addr, &bob, &path).await.status(), 404);

    // A mirror of another repository isn't found through this one.
    let other = format!("/repositories/{}/push-mirrors/{id}", w.target_id);
    assert_eq!(
        delete(&w.client, w.addr, &w.admin, &other).await.status(),
        404
    );

    for i in 1..10 {
        w.create_mirror(
            json!({ "url": format!("https://93.184.215.14/{i}.git"), "branches": ["main"] }),
        )
        .await;
    }
    let response = post(
        &w.client,
        w.addr,
        &w.admin,
        &w.route("push-mirrors"),
        &json!({ "url": public, "branches": ["main"] }),
    )
    .await;
    refused(response, 400, "at most 10 push mirrors").await;

    assert_eq!(
        delete(&w.client, w.addr, &w.admin, &path).await.status(),
        204
    );
    assert_eq!(
        delete(&w.client, w.addr, &w.admin, &path).await.status(),
        404
    );
}
