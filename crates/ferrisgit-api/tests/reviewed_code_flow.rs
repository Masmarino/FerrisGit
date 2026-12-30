//! What lands is what was read, by whom, and who may move, take away or hear about what isn't theirs.

mod common;

use common::http::{Api, add_collaborator, create_user, delete, mint_api_token, patch, post};
use common::{USER_PASSWORD, assert_error, poll_until};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::path::{Path, PathBuf};
use std::time::Duration;

const ADMIN: &str = "adminpassword123";

/// `admin/hello` with one commit on `main`, where alice contributes and carol maintains.
struct World {
    api: Api,
    admin: String,
    alice: String,
    carol: String,
    repo: String,
    dir: tempfile::TempDir,
}

impl World {
    async fn new(pool: PgPool) -> Self {
        let api = Api::start(pool).await;
        let admin = api.login("admin", ADMIN).await;
        let repo = api
            .post(
                &admin,
                "/repositories",
                json!({ "name": "hello", "visibility": "private" }),
            )
            .await["id"]
            .as_str()
            .unwrap()
            .to_string();
        for (name, role) in [("alice", "contributor"), ("carol", "maintainer")] {
            create_user(&api.client, api.addr, &admin, name).await;
            add_collaborator(&api.client, api.addr, &admin, &repo, name, role).await;
        }
        let world = Self {
            alice: api.login("alice", USER_PASSWORD).await,
            carol: api.login("carol", USER_PASSWORD).await,
            admin,
            repo,
            api,
            dir: tempfile::tempdir().unwrap(),
        };
        let work = world.clone_as("admin", &world.admin).await;
        world.commit(&work, "README.md").await;
        world
            .git(&["push", "-q", "origin", "HEAD:main"], &work)
            .await;
        world
    }

    async fn git(&self, args: &[&str], cwd: &Path) -> String {
        common::git::git(args, cwd).await
    }

    async fn commit(&self, work: &Path, file: &str) {
        common::git::commit_file(work, file, &format!("{file}\n"), file).await;
    }

    async fn clone_as(&self, name: &str, session: &str) -> PathBuf {
        let token = mint_api_token(&self.api.client, self.api.addr, session, "git").await;
        let url = format!("http://{name}:{token}@{}/admin/hello.git", self.api.addr);
        self.git(&["clone", "-q", &url, name], self.dir.path())
            .await;
        self.dir.path().join(name)
    }

    /// alice's merge request from `change` into `main`, and her clone.
    async fn merge_request(&self) -> (String, PathBuf) {
        let work = self.clone_as("alice", &self.alice).await;
        self.git(&["checkout", "-q", "-B", "change", "origin/main"], &work)
            .await;
        self.commit(&work, "change.txt").await;
        self.git(&["push", "-q", "origin", "change"], &work).await;
        let mr = self
            .api
            .post(
                &self.alice,
                &format!("/repositories/{}/merge-requests", self.repo),
                json!({ "sourceBranch": "change", "targetBranch": "main", "title": "Change", "description": "" }),
            )
            .await;
        (mr["id"].as_str().unwrap().to_string(), work)
    }

    async fn post(&self, session: &str, path: &str, body: Value) -> reqwest::Response {
        post(&self.api.client, self.api.addr, session, path, &body).await
    }

    /// The commit the diff was read at.
    async fn read(&self, session: &str, mr: &str) -> String {
        let res = common::http::get(
            &self.api.client,
            self.api.addr,
            session,
            &format!("/merge-requests/{mr}/diff"),
        )
        .await;
        res.headers()["ferrisgit-source-sha"]
            .to_str()
            .unwrap()
            .to_string()
    }
}

#[sqlx::test]
async fn a_push_after_the_diff_was_read_stops_the_review_and_the_merge(pool: PgPool) {
    let w = World::new(pool).await;
    let (mr, work) = w.merge_request().await;
    let read = w.read(&w.carol, &mr).await;

    w.commit(&work, "late.txt").await;
    w.git(&["push", "-q", "origin", "change"], &work).await;

    let message = "commits were pushed to this merge request since you read it: review them first";
    let reviews = format!("/merge-requests/{mr}/reviews");
    let review = json!({ "decision": "approved", "sourceSha": read });
    assert_error(w.post(&w.carol, &reviews, review).await, 409, message).await;
    let merge = format!("/merge-requests/{mr}/merge");
    let late = w.post(&w.carol, &merge, json!({ "sourceSha": read })).await;
    assert_error(late, 409, message).await;

    let read = w.read(&w.carol, &mr).await;
    let review = json!({ "decision": "approved", "sourceSha": read });
    assert_eq!(w.post(&w.carol, &reviews, review).await.status(), 200);
    let merged = w.post(&w.carol, &merge, json!({ "sourceSha": read })).await;
    assert_eq!(merged.status(), 200);
}

#[sqlx::test]
async fn whoever_pushed_to_a_merge_request_cannot_approve_it(pool: PgPool) {
    let w = World::new(pool.clone()).await;
    let (mr, _) = w.merge_request().await;
    let work = w.clone_as("carol", &w.carol).await;
    w.git(&["checkout", "-q", "-B", "change", "origin/change"], &work)
        .await;
    w.commit(&work, "hers.txt").await;
    w.git(&["push", "-q", "origin", "change"], &work).await;
    poll_until(
        || async {
            let recorded: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM merge_request_events WHERE kind = 'commits_pushed'",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            (recorded == 1).then_some(Value::Null)
        },
        Duration::from_secs(20),
        "the push is recorded",
    )
    .await;

    let reviews = format!("/merge-requests/{mr}/reviews");
    let own = w
        .post(&w.carol, &reviews, json!({ "decision": "approved" }))
        .await;
    assert_error(
        own,
        400,
        "you pushed commits to this merge request: somebody else has to approve them",
    )
    .await;
    // Asking for changes stays possible, and somebody else may approve.
    for (session, decision) in [(&w.carol, "changes_requested"), (&w.admin, "approved")] {
        let res = w
            .post(session, &reviews, json!({ "decision": decision }))
            .await;
        assert_eq!(res.status(), 200, "{decision}");
    }
}

#[sqlx::test]
async fn a_contributor_creates_tags_and_leaves_the_existing_ones_alone(pool: PgPool) {
    let w = World::new(pool).await;
    let work = w.clone_as("alice", &w.alice).await;
    w.git(&["tag", "v1"], &work).await;
    w.git(&["push", "-q", "origin", "v1"], &work).await;
    w.commit(&work, "next.txt").await;
    w.git(&["tag", "-f", "v1"], &work).await;

    for push in [
        vec!["push", "--force", "origin", "v1"],
        vec!["push", "origin", ":refs/tags/v1"],
    ] {
        let out = tokio::process::Command::new("git")
            .args(&push)
            .current_dir(&work)
            .output()
            .await
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{push:?}");
        assert!(
            said.contains("tag 'v1' exists: only a Maintainer can move or delete it"),
            "{said}"
        );
    }

    let work = w.clone_as("carol", &w.carol).await;
    w.git(&["push", "-q", "origin", ":refs/tags/v1"], &work)
        .await;
}

#[sqlx::test]
async fn only_its_owner_transfers_or_deletes_a_personal_repository(pool: PgPool) {
    let w = World::new(pool).await;
    let path = format!("/repositories/by-id/{}", w.repo);
    let message = "only the owner of a personal repository can transfer or delete it";
    let (client, addr) = (&w.api.client, w.api.addr);

    let transfer = patch(
        client,
        addr,
        &w.carol,
        &path,
        &json!({ "namespace": "carol" }),
    )
    .await;
    assert_error(transfer, 403, message).await;
    assert_error(delete(client, addr, &w.carol, &path).await, 403, message).await;
    let described = patch(
        client,
        addr,
        &w.carol,
        &path,
        &json!({ "description": "Hi" }),
    )
    .await;
    assert_eq!(described.status(), 200, "the rest stays a Maintainer's");

    assert_eq!(delete(client, addr, &w.admin, &path).await.status(), 204);
}

#[sqlx::test]
async fn losing_access_ends_the_notifications(pool: PgPool) {
    let w = World::new(pool).await;
    let (mr, _) = w.merge_request().await;
    let comments = format!("/merge-requests/{mr}/comments");
    let comment = json!({ "body": "Read this" });
    let unread = || async {
        w.api
            .get(&w.alice, "/notifications")
            .await
            .to_string()
            .matches("merge_request_commented")
            .count()
    };

    assert!(
        w.post(&w.carol, &comments, comment.clone())
            .await
            .status()
            .is_success()
    );
    assert_eq!(unread().await, 1);

    let removed = delete(
        &w.api.client,
        w.api.addr,
        &w.admin,
        &format!("/repositories/{}/collaborators/alice", w.repo),
    )
    .await;
    assert_eq!(removed.status(), 204);
    assert!(
        w.post(&w.carol, &comments, comment)
            .await
            .status()
            .is_success()
    );
    assert_eq!(unread().await, 1, "nothing about what she can't read");
    let all = w.api.get(&w.alice, "/notifications").await.to_string();
    assert!(all.contains("collaborator_removed"), "{all}");
}

#[sqlx::test]
async fn the_pipeline_editor_creates_no_protected_branch_for_a_contributor(pool: PgPool) {
    let w = World::new(pool).await;
    w.api
        .post(
            &w.admin,
            &format!("/repositories/{}/protected-branches", w.repo),
            json!({ "pattern": "*" }),
        )
        .await;
    let definition = format!("/repositories/{}/pipeline-definition", w.repo);
    let base = w.api.get(&w.alice, &definition).await["baseSha"].clone();
    let proposal = json!({
        "yaml": "stages: [test]\njobs:\n  unit:\n    stage: test\n    image: alpine\n    script: [\"true\"]\n",
        "baseSha": base, "title": "", "description": "",
    });
    let path = format!("{definition}/proposal");

    let refused = w.post(&w.alice, &path, proposal.clone()).await;
    assert_eq!(refused.status(), 400);
    let said = refused.text().await.unwrap();
    assert!(said.contains("only a Maintainer can create it"), "{said}");
    assert_eq!(w.post(&w.carol, &path, proposal).await.status(), 200);
}

#[sqlx::test]
async fn a_repository_and_a_person_can_be_given_a_limit(pool: PgPool) {
    let w = World::new(pool).await;
    let settings = |body: Value| {
        let request = w
            .api
            .client
            .put(format!("http://{}/api/admin/settings", w.api.addr));
        request.bearer_auth(&w.admin).json(&body).send()
    };
    for (body, message) in [
        (
            json!({ "maxRepositorySizeMb": 0 }),
            "max_repository_size_mb must be at least 1",
        ),
        (
            json!({ "maxRepositoriesPerUser": -1 }),
            "max_repositories_per_user can't be negative",
        ),
    ] {
        assert_error(settings(body).await.unwrap(), 400, message).await;
    }

    let work = w.dir.path().join("admin");
    let mut state = 1u32;
    let noise: Vec<u8> = std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    })
    .take(1_500_000)
    .collect();
    std::fs::write(work.join("noise.bin"), noise).unwrap();
    w.commit(&work, "big.md").await;
    w.git(&["push", "-q", "origin", "HEAD:main"], &work).await;

    let limits = json!({ "maxRepositorySizeMb": 1, "maxRepositoriesPerUser": 1 });
    let saved = settings(limits).await.unwrap();
    assert_eq!(saved.status(), 200);
    w.commit(&work, "after.md").await;
    let push = tokio::process::Command::new("git")
        .args(["push", "-q", "origin", "HEAD:main"])
        .current_dir(&work)
        .output()
        .await
        .unwrap();
    assert!(
        !push.status.success(),
        "the repository already holds more than its limit"
    );
    let another = json!({ "name": "another", "visibility": "private" });
    let refused = post(
        &w.api.client,
        w.api.addr,
        &w.admin,
        "/repositories",
        &another,
    )
    .await;
    assert_eq!(refused.status(), 409);
    w.api.post(&w.alice, "/repositories", another.clone()).await;

    let none = json!({ "maxRepositorySizeMb": null, "maxRepositoriesPerUser": null });
    let saved = settings(none).await.unwrap();
    let saved: Value = saved.json().await.unwrap();
    assert_eq!(saved["maxRepositorySizeMb"], Value::Null);
    w.git(&["push", "-q", "origin", "HEAD:main"], &work).await;
    w.api.post(&w.admin, "/repositories", another).await;
}
