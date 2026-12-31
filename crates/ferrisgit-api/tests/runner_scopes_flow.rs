//! Runners of a repository, a group or a user (#68): they only get the jobs, the variables and the code of what they
//! serve, they come before the instance's, and only those who manage the scope register, change or revoke them.

mod common;

use common::git::push_files;
use common::http::{
    Api, add_collaborator, create_user, delete, get, mint_api_token, patch, post, post_anon,
    post_empty, put,
};
use common::{USER_PASSWORD, assert_error};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::sync::atomic::{AtomicUsize, Ordering};

const PIPELINE_FILE: &str = r#"stages: [test]
jobs:
  unit: { stage: test, image: alpine, script: ["true"] }
"#;

struct World {
    api: Api,
    admin: String,
    /// Owns `alice/one` and `alice/two`, and maintains the group `acme` with `acme/backend/api`.
    alice: String,
    alice_git: String,
    one: String,
    two: String,
    pool: PgPool,
    pushes: AtomicUsize,
}

impl World {
    async fn start(pool: PgPool) -> Self {
        let api = Api::start(pool.clone()).await;
        let admin = api.login("admin", "adminpassword123").await;
        create_user(&api.client, api.addr, &admin, "alice").await;
        let alice = api.login("alice", USER_PASSWORD).await;
        let alice_git = mint_api_token(&api.client, api.addr, &alice, "dev").await;
        let mut ids = Vec::new();
        for name in ["one", "two"] {
            let body = json!({ "name": name, "visibility": "private" });
            let repo = api.post(&alice, "/repositories", body).await;
            ids.push(repo["id"].as_str().unwrap().to_string());
        }
        let two = ids.pop().unwrap();
        let one = ids.pop().unwrap();
        Self {
            api,
            admin,
            alice,
            alice_git,
            one,
            two,
            pool,
            pushes: AtomicUsize::new(0),
        }
    }

    /// Starts a pipeline of one job in the repository at `path`, on a branch of its own.
    async fn push(&self, path: &str) {
        self.push_pipeline(path, PIPELINE_FILE).await;
    }

    async fn push_pipeline(&self, path: &str, pipeline: &str) {
        let url = format!(
            "http://alice:{}@{}/{path}.git",
            self.alice_git, self.api.addr
        );
        let files: [(&str, &[u8]); 1] = [(".ferrisgit-ci.yml", pipeline.as_bytes())];
        let branch = format!("ci-{}", self.pushes.fetch_add(1, Ordering::Relaxed));
        assert!(push_files(&url, &branch, "ci", &files).await);
    }

    /// Registers a runner with `POST {path}` and gives its id and token.
    async fn runner(&self, session: &str, path: &str) -> (String, String) {
        let body = json!({ "name": "mac-mini", "tags": [] });
        let runner = self.api.post(session, path, body).await;
        let field = |name: &str| runner[name].as_str().unwrap().to_string();
        (field("id"), field("token"))
    }

    /// The job this runner is given, if any.
    async fn claim(&self, runner: &str) -> Option<Value> {
        let route = "/runner/jobs/claim";
        let response = post_empty(&self.api.client, self.api.addr, runner, route).await;
        match response.status().as_u16() {
            204 => None,
            200 => Some(response.json().await.unwrap()),
            other => panic!("claim answered {other}"),
        }
    }

    async fn claimed_repository(&self, runner: &str) -> Option<String> {
        let job = self.claim(runner).await?;
        Some(job["repositoryName"].as_str().unwrap().to_string())
    }

    /// Makes every runner look as if it had stopped calling a while ago.
    async fn silence_runners(&self) {
        sqlx::query("UPDATE runners SET last_heartbeat_at = now() - interval '10 minutes'")
            .execute(&self.pool)
            .await
            .unwrap();
    }

    async fn can_read(&self, runner: &str, path: &str) -> bool {
        let url = format!(
            "http://{}/{path}.git/info/refs?service=git-upload-pack",
            self.api.addr
        );
        let request = self
            .api
            .client
            .get(url)
            .basic_auth("runner", Some(runner.to_string()));
        request.send().await.unwrap().status() == 200
    }

    /// `acme/backend/api`, a repository of a subgroup. Gives the ids of `acme` and of the repository.
    async fn group_repository(&self) -> (String, String) {
        let body = json!({ "name": "acme", "description": "" });
        let acme = self.api.post(&self.alice, "/groups", body).await;
        let acme = acme["id"].as_str().unwrap().to_string();
        let route = format!("/groups/{acme}/subgroups");
        let body = json!({ "name": "backend", "description": "" });
        self.api.post(&self.alice, &route, body).await;
        let body = json!({ "name": "api", "visibility": "private", "groupPath": "acme/backend" });
        let repo = self.api.post(&self.alice, "/repositories", body).await;
        (acme, repo["id"].as_str().unwrap().to_string())
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_repositorys_runner_never_gets_another_repositorys_job_secret_or_code(pool: PgPool) {
    let w = World::start(pool).await;
    for (id, value) in [(&w.one, "secret-of-one"), (&w.two, "secret-of-two")] {
        let route = format!("/repositories/{id}/ci-variables");
        let body =
            json!({ "key": "DEPLOY_KEY", "value": value, "masked": true, "protected": false });
        let created = post(&w.api.client, w.api.addr, &w.alice, &route, &body).await;
        assert!(created.status().is_success());
    }
    let route = format!("/repositories/{}/runners", w.one);
    let (_, runner) = w.runner(&w.alice, &route).await;

    w.push("alice/two").await;
    assert!(
        w.claim(&runner).await.is_none(),
        "a job of another repository"
    );
    w.push("alice/one").await;
    let job = w.claim(&runner).await.expect("its own repository's job");
    assert_eq!(job["repositoryName"], "one");
    assert_eq!(job["ciVariables"]["DEPLOY_KEY"], "secret-of-one");
    assert!(!job.to_string().contains("secret-of-two"));
    assert!(w.claim(&runner).await.is_none());

    assert!(w.can_read(&runner, "alice/one").await);
    assert!(!w.can_read(&runner, "alice/two").await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_users_runner_serves_their_personal_repositories_and_a_groups_its_subgroups(
    pool: PgPool,
) {
    let w = World::start(pool).await;
    let (acme, _) = w.group_repository().await;
    let (_, mine) = w.runner(&w.alice, "/me/runners").await;
    let (_, groups) = w.runner(&w.alice, &format!("/groups/{acme}/runners")).await;

    // Alice created the group's repository, but it isn't one of her personal ones.
    w.push("acme/backend/api").await;
    assert_eq!(w.claimed_repository(&mine).await, None);
    assert!(!w.can_read(&mine, "acme/backend/api").await);
    assert!(w.can_read(&groups, "acme/backend/api").await);
    assert_eq!(w.claimed_repository(&groups).await.as_deref(), Some("api"));

    w.push("alice/one").await;
    assert_eq!(w.claimed_repository(&groups).await, None);
    assert!(!w.can_read(&groups, "alice/one").await);
    assert_eq!(w.claimed_repository(&mine).await.as_deref(), Some("one"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_job_goes_to_the_closest_runner_that_is_ready_then_to_the_instances(pool: PgPool) {
    let w = World::start(pool).await;
    let (_, instances) = w.runner(&w.admin, "/admin/runners").await;
    let (_, owners) = w.runner(&w.alice, "/me/runners").await;
    let route = format!("/repositories/{}/runners", w.one);
    let (_, own) = w.runner(&w.alice, &route).await;

    // Runners that never called aren't waited for.
    w.push("alice/one").await;
    assert!(w.claim(&instances).await.is_some());

    // All three are calling now: the repository's first, then the owner's, then the instance's.
    assert!(w.claim(&own).await.is_none());
    assert!(w.claim(&owners).await.is_none());
    w.push("alice/one").await;
    assert!(
        w.claim(&instances).await.is_none(),
        "left to closer runners"
    );
    assert!(w.claim(&owners).await.is_none(), "left to the repository's");
    assert!(w.claim(&own).await.is_some());

    // The repository's is busy: the next job is its owner's.
    w.push("alice/one").await;
    assert!(w.claim(&instances).await.is_none());
    assert!(w.claim(&owners).await.is_some());

    // Both are busy: the instance takes over.
    w.push("alice/one").await;
    assert!(w.claim(&instances).await.is_some());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_repository_can_refuse_the_instances_runners(pool: PgPool) {
    let w = World::start(pool).await;
    let (_, instances) = w.runner(&w.admin, "/admin/runners").await;
    let (_, owners) = w.runner(&w.alice, "/me/runners").await;
    let settings = format!("/repositories/{}/runner-settings", w.one);
    let own_only = |value: bool| {
        let body = json!({ "ownRunnersOnly": value });
        let (w, settings) = (&w, &settings);
        async move { put(&w.api.client, w.api.addr, &w.alice, settings, &body).await }
    };
    assert_eq!(own_only(true).await.status(), 204);
    let route = format!("/repositories/{}/runners", w.one);
    let listed = w.api.get(&w.alice, &route).await;
    assert_eq!(listed["ownRunnersOnly"], true);

    w.push("alice/one").await;
    w.silence_runners().await;
    assert!(w.claim(&instances).await.is_none(), "even with nobody else");
    assert!(!w.can_read(&instances, "alice/one").await);
    assert!(w.can_read(&instances, "alice/two").await);
    assert!(w.claim(&owners).await.is_some());

    assert_eq!(own_only(false).await.status(), 204);
    w.push("alice/one").await;
    assert!(w.claim(&instances).await.is_some());
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_instances_limit_of_simultaneous_jobs_leaves_scoped_runners_alone(pool: PgPool) {
    let w = World::start(pool).await;
    let limit = json!({ "maxConcurrentJobs": 1 });
    let saved = put(
        &w.api.client,
        w.api.addr,
        &w.admin,
        "/admin/settings",
        &limit,
    )
    .await;
    assert!(saved.status().is_success());
    let (_, owners) = w.runner(&w.alice, "/me/runners").await;
    let (_, instances) = w.runner(&w.admin, "/admin/runners").await;
    let (_, second) = w.runner(&w.admin, "/admin/runners").await;
    for _ in 0..4 {
        w.push("alice/one").await;
    }
    // A scoped runner's job doesn't use up the instance's limit, and the limit doesn't hold a scoped runner back.
    assert!(w.claim(&owners).await.is_some());
    assert!(w.claim(&instances).await.is_some());
    assert!(w.claim(&second).await.is_none(), "the limit is reached");
    assert!(w.claim(&owners).await.is_some());
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_who_manages_a_scope_manages_its_runners(pool: PgPool) {
    let w = World::start(pool).await;
    let (client, addr) = (&w.api.client, w.api.addr);
    create_user(client, addr, &w.admin, "bob").await;
    let bob = w.api.login("bob", USER_PASSWORD).await;
    add_collaborator(client, addr, &w.alice, &w.one, "bob", "contributor").await;
    let (acme, _) = w.group_repository().await;
    let member = json!({ "username": "bob", "role": "contributor" });
    w.api
        .post(&w.alice, &format!("/groups/{acme}/members"), member)
        .await;

    let body = json!({ "name": "rogue", "tags": [] });
    for (base, missing) in [
        (format!("/repositories/{}", w.one), "repository"),
        (format!("/groups/{acme}"), "group"),
    ] {
        let runners = format!("{base}/runners");
        let (id, _) = w.runner(&w.alice, &runners).await;
        let runner = format!("{runners}/{id}");
        let token = format!("{base}/runner-registration-token");
        for refused in [
            get(client, addr, &bob, &runners).await,
            post(client, addr, &bob, &runners, &body).await,
            patch(client, addr, &bob, &runner, &json!({ "name": "x" })).await,
            delete(client, addr, &bob, &runner).await,
            post_empty(client, addr, &bob, &token).await,
            delete(client, addr, &bob, &token).await,
        ] {
            assert_error(refused, 404, missing).await;
        }
    }
    let settings = format!("/repositories/{}/runner-settings", w.one);
    let refused = put(
        client,
        addr,
        &bob,
        &settings,
        &json!({ "ownRunnersOnly": true }),
    )
    .await;
    assert_error(refused, 404, "repository").await;

    // A runner is only reached from its own scope, even by someone who manages both.
    let (mine, _) = w.runner(&w.alice, "/me/runners").await;
    let elsewhere = format!("/repositories/{}/runners/{mine}", w.one);
    assert_error(
        delete(client, addr, &w.alice, &elsewhere).await,
        404,
        "runner",
    )
    .await;
    let bobs = format!("/me/runners/{mine}");
    assert_error(delete(client, addr, &bob, &bobs).await, 404, "runner").await;
    // Nor does the instance's page open to anyone but an administrator.
    let refused = get(client, addr, &w.alice, "/admin/runners").await;
    assert_error(refused, 401, "admin access required").await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn runners_are_listed_changed_and_revoked_in_their_scope_and_by_an_administrator(
    pool: PgPool,
) {
    let w = World::start(pool).await;
    let (client, addr) = (&w.api.client, w.api.addr);
    let (acme, _) = w.group_repository().await;
    let of_repo = format!("/repositories/{}/runners", w.one);
    let of_group = format!("/groups/{acme}/runners");
    w.runner(&w.admin, "/admin/runners").await;
    let (mine, _) = w.runner(&w.alice, "/me/runners").await;
    w.runner(&w.alice, &of_group).await;
    let (id, token) = w.runner(&w.alice, &of_repo).await;

    let mut scopes: Vec<(String, Option<String>)> = Vec::new();
    for runner in w
        .api
        .get(&w.admin, "/admin/runners")
        .await
        .as_array()
        .unwrap()
    {
        let scope = &runner["scope"];
        scopes.push((
            scope["kind"].as_str().unwrap().to_string(),
            scope["path"].as_str().map(str::to_string),
        ));
    }
    scopes.sort();
    let scope = |kind: &str, path: Option<&str>| (kind.to_string(), path.map(str::to_string));
    assert_eq!(
        scopes,
        [
            scope("group", Some("acme")),
            scope("instance", None),
            scope("repository", Some("alice/one")),
            scope("user", Some("alice")),
        ]
    );
    for route in [of_repo.as_str(), of_group.as_str(), "/me/runners"] {
        let listed = w.api.get(&w.alice, route).await;
        assert_eq!(listed["runners"].as_array().unwrap().len(), 1, "{route}");
        assert_eq!(listed["registrationTokenConfigured"], false);
    }

    let renamed = w
        .api
        .patch(
            &w.alice,
            &format!("{of_repo}/{id}"),
            json!({ "name": " studio " }),
        )
        .await;
    assert_eq!(renamed["name"], "studio");
    let nameless = patch(
        client,
        addr,
        &w.alice,
        &format!("{of_repo}/{id}"),
        &json!({ "name": " " }),
    )
    .await;
    assert_error(nameless, 400, "a runner needs a name").await;

    let retagged = w
        .api
        .patch(
            &w.alice,
            &format!("{of_repo}/{id}"),
            json!({ "tags": ["gpu", " linux "] }),
        )
        .await;
    assert_eq!(retagged["name"], "studio");
    assert_eq!(retagged["tags"], json!(["gpu", "linux"]));
    let unchanged = patch(
        client,
        addr,
        &w.alice,
        &format!("{of_repo}/{id}"),
        &json!({}),
    )
    .await;
    assert_error(unchanged, 400, "give the runner a new name or new tags").await;

    // Revoked in the middle of a job, it loses its token and the job goes back to waiting.
    w.push("alice/one").await;
    assert!(w.claim(&token).await.is_some());
    let revoked = delete(client, addr, &w.alice, &format!("{of_repo}/{id}")).await;
    assert_eq!(revoked.status(), 204);
    let refused = post_empty(client, addr, &token, "/runner/jobs/claim").await;
    assert_error(refused, 401, "invalid runner token").await;
    let (_, next) = w.runner(&w.alice, &of_repo).await;
    assert!(w.claim(&next).await.is_some());

    let by_admin = format!("/admin/runners/{mine}");
    let renamed = w
        .api
        .patch(&w.admin, &by_admin, json!({ "name": "shared", "tags": [] }))
        .await;
    assert_eq!(renamed["scope"]["path"], "alice");
    assert_eq!(
        delete(client, addr, &w.admin, &by_admin).await.status(),
        204
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn new_tags_count_from_the_next_job_a_runner_asks_for(pool: PgPool) {
    let w = World::start(pool).await;
    let route = format!("/repositories/{}/runners", w.one);
    let (id, token) = w.runner(&w.alice, &route).await;
    let tagged = PIPELINE_FILE.replace("image: alpine", "image: alpine, tags: [gpu]");
    w.push_pipeline("alice/one", &tagged).await;
    assert!(w.claim(&token).await.is_none(), "it lacks the job's tag");

    let runner = format!("{route}/{id}");
    w.api
        .patch(&w.alice, &runner, json!({ "tags": ["gpu"] }))
        .await;
    assert_eq!(w.claimed_repository(&token).await.as_deref(), Some("one"));

    w.push_pipeline("alice/one", &tagged).await;
    w.api.patch(&w.alice, &runner, json!({ "tags": [] })).await;
    assert!(w.claim(&token).await.is_none(), "the tag is gone");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_registration_token_registers_machines_in_its_own_scope(pool: PgPool) {
    let w = World::start(pool).await;
    let (client, addr) = (&w.api.client, w.api.addr);
    let route = format!("/repositories/{}/runner-registration-token", w.one);
    let new_token = || async {
        let created = post_empty(client, addr, &w.alice, &route).await;
        assert_eq!(created.status(), 201);
        let body: Value = created.json().await.unwrap();
        body["token"].as_str().unwrap().to_string()
    };
    let register = |token: String| async move {
        let body = json!({ "registration_token": token, "name": "vps-2", "tags": [] });
        post_anon(client, addr, "/runner/register", &body).await
    };

    let first = new_token().await;
    let registered: Value = register(first.clone()).await.json().await.unwrap();
    let runner = registered["token"].as_str().unwrap();
    assert!(w.can_read(runner, "alice/one").await);
    assert!(!w.can_read(runner, "alice/two").await);

    // Replaced, then removed: the old tokens register nobody any more, and the runner keeps working.
    let second = new_token().await;
    assert_error(register(first).await, 401, "invalid registration token").await;
    assert_eq!(register(second.clone()).await.status(), 200);
    let removed = delete(client, addr, &w.alice, &route).await;
    assert_eq!(removed.status(), 204);
    assert_error(register(second).await, 401, "invalid registration token").await;
    assert!(w.can_read(runner, "alice/one").await);
}
