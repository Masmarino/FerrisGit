//! The findings read from the SARIF reports of `ferrisgit-scan`: a branch follows them from a commit to the next, a merge
//! request is told what it brings, and what is past its time is deleted.

mod common;

use std::path::PathBuf;

use chrono::{Duration, Utc};
use common::git::{commit_file, git};
use common::http::{create_user, get, get_json, login, mint_api_token, post_empty, post_json};
use common::{USER_PASSWORD, assert_error};
use ferrisgit_domain::finding::{BASELINE_KEPT, CLOSED_KEPT, MERGED_KEPT, SCANS_KEPT};
use serde_json::{Value, json};

const PIPELINE_FILE: &str = r#"stages: [test]
jobs:
  scan: { stage: test, image: alpine, script: ["ferrisgit-scan ."] }
"#;
const SOURCE: &str = "ferrisgit-scan/secrets";

/// A report whose findings are each named by a letter, and `problem` if it didn't end well.
fn report(findings: &str, problem: Option<&str>) -> Value {
    let results: Vec<Value> = findings
        .chars()
        .map(|letter| {
            json!({
                "ruleId": "a-rule",
                "message": { "text": format!("Found {letter}") },
                "locations": [{ "physicalLocation": {
                    "artifactLocation": { "uri": format!("src/{letter}.rs") },
                    "region": { "startLine": 3, "endLine": 4 },
                } }],
                "partialFingerprints": { "ferrisgitScan/v1": letter.to_string().repeat(64) },
                "properties": { "severity": if letter == 'a' { "critical" } else { "low" } },
            })
        })
        .collect();
    let mut invocation = json!({ "executionSuccessful": problem.is_none() });
    if let Some(problem) = problem {
        invocation["toolExecutionNotifications"] = json!([{ "message": { "text": problem } }]);
    }
    json!({ "version": "2.1.0", "runs": [{
        "tool": { "driver": { "name": "ferrisgit-scan", "rules": [{
            "id": "a-rule",
            "shortDescription": { "text": "A rule" },
            "help": { "markdown": "Do `this`." },
            "helpUri": "https://example.com/a-rule",
        }] } },
        "automationDetails": { "id": SOURCE },
        "invocations": [invocation],
        "results": results,
    }] })
}

/// A job that runs, with what it takes to attach reports to it.
struct Running {
    job_id: String,
    token: String,
    pipeline_id: String,
}

struct World {
    client: reqwest::Client,
    admin: String,
    repo_id: String,
    runner: String,
    app: common::App,
    work: PathBuf,
    _parent: tempfile::TempDir,
}

impl World {
    async fn start(pool: sqlx::PgPool) -> Self {
        let app = common::spawn_app(pool).await;
        let client = reqwest::Client::new();
        let admin = login(&client, app.addr, "admin", "adminpassword123").await;
        let repo = json!({ "name": "hello", "visibility": "private" });
        let repo: Value = post_json(&client, app.addr, &admin, "/repositories", &repo).await;
        let runner = json!({ "name": "one", "tags": [] });
        let runner: Value = post_json(&client, app.addr, &admin, "/admin/runners", &runner).await;
        let parent = tempfile::tempdir().unwrap();
        let token = mint_api_token(&client, app.addr, &admin, "dev").await;
        let url = format!("http://admin:{token}@{}/admin/hello.git", app.addr);
        git(&["clone", "-q", &url, "work"], parent.path()).await;
        let work = parent.path().join("work");
        commit_file(&work, ".ferrisgit-ci.yml", PIPELINE_FILE, "ci").await;
        Self {
            client,
            admin,
            repo_id: repo["id"].as_str().unwrap().to_string(),
            runner: runner["token"].as_str().unwrap().to_string(),
            app,
            work,
            _parent: parent,
        }
    }

    async fn get(&self, route: &str) -> Value {
        get_json(&self.client, self.app.addr, &self.admin, route).await
    }

    /// The findings of a branch, the default one without `branch` in `query`.
    async fn on_branch(&self, query: &str) -> Value {
        self.get(&format!("/repositories/{}/findings{query}", self.repo_id))
            .await
    }

    /// The next job that waits.
    async fn claim(&self) -> Running {
        let response = post_empty(
            &self.client,
            self.app.addr,
            &self.runner,
            "/runner/jobs/claim",
        )
        .await;
        assert_eq!(response.status(), 200);
        let claimed: Value = response.json().await.unwrap();
        let variable = |name: &str| claimed["ciVariables"][name].as_str().unwrap().to_string();
        Running {
            job_id: claimed["id"].as_str().unwrap().to_string(),
            token: variable("CI_JOB_TOKEN"),
            pipeline_id: variable("CI_PIPELINE_ID"),
        }
    }

    async fn claim_in(&self, pipeline_id: &str) -> Running {
        loop {
            let running = self.claim().await;
            if running.pipeline_id == pipeline_id {
                return running;
            }
        }
    }

    /// Commits to the current branch, pushes it and starts its job.
    async fn push(&self, branch: &str, content: &str) -> Running {
        commit_file(&self.work, "file.txt", content, content).await;
        let refspec = format!("HEAD:refs/heads/{branch}");
        git(&["push", "-q", "origin", &refspec], &self.work).await;
        self.claim().await
    }

    /// Attaches `report` to the job, and returns what its scan counted.
    async fn attach(&self, running: &Running, report: Value) -> Value {
        let response = self
            .client
            .post(format!(
                "http://{}/api/jobs/{}/reports/sarif",
                self.app.addr, running.job_id
            ))
            .bearer_auth(&running.token)
            .body(report.to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 201, "{}", response.text().await.unwrap());
        let scans = self
            .get(&format!("/pipelines/{}/scans", running.pipeline_id))
            .await;
        assert_eq!(scans.as_array().unwrap().len(), 1, "{scans:#}");
        scans[0].clone()
    }

    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(&self.app.pool)
            .await
            .unwrap()
    }
}

/// `total`, `newCount` and `closedCount` of a scan.
fn counts(scan: &Value) -> [Option<i64>; 3] {
    ["total", "newCount", "closedCount"].map(|name| scan[name].as_i64())
}

/// The letter of each finding.
fn letters(findings: &Value) -> String {
    findings
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| &finding["fingerprint"].as_str().unwrap()[..1])
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_branch_follows_its_findings_from_a_commit_to_the_next(pool: sqlx::PgPool) {
    let w = World::start(pool).await;
    let empty = w.on_branch("").await;
    assert_eq!(empty["findings"], json!([]));

    let first = w.push("main", "one").await;
    let scan = w.attach(&first, report("ba", None)).await;
    assert_eq!(counts(&scan), [Some(2), None, None], "nothing came before");
    let found = w.on_branch("").await;
    assert_eq!(found["branch"], "main");
    assert_eq!(found["baselines"][0]["openCount"], 2);
    assert_eq!(letters(&found["findings"]), "ab", "the most serious first");
    let finding = &found["findings"][0];
    assert_eq!(finding["source"], SOURCE);
    assert_eq!(finding["reportName"], "sarif");
    assert_eq!(finding["severity"], "critical");
    assert_eq!(finding["path"], "src/a.rs");
    assert_eq!(
        (&finding["firstLine"], &finding["lastLine"]),
        (&json!(3), &json!(4))
    );
    assert_eq!(
        finding["rule"],
        json!({ "id": "a-rule", "title": "A rule", "help": "Do `this`.", "url": "https://example.com/a-rule" })
    );
    assert_eq!(
        letters(&w.on_branch("?severity=low").await["findings"]),
        "b"
    );
    assert_eq!(letters(&w.on_branch("?source=other").await["findings"]), "");
    assert_eq!(letters(&w.on_branch("?branch=other").await["findings"]), "");

    // `b` is gone, `c` is new.
    let second = w.push("main", "two").await;
    let scan = w.attach(&second, report("ac", None)).await;
    assert_eq!(counts(&scan), [Some(2), Some(1), Some(1)]);
    let closed = w.on_branch("?status=closed").await;
    assert_eq!(letters(&closed["findings"]), "b");
    assert_eq!(closed["findings"][0]["closedCommit"], scan["commitSha"]);

    // A scan that didn't end closes nothing.
    let third = w.push("main", "three").await;
    let scan = w.attach(&third, report("", Some("the disk is gone"))).await;
    assert_eq!(counts(&scan), [Some(0), Some(0), None]);
    assert_eq!(scan["problem"], "the disk is gone");
    let found = w.on_branch("").await;
    assert_eq!(letters(&found["findings"]), "ac");
    assert_eq!(found["baselines"][0]["problem"], "the disk is gone");

    // `b` comes back.
    let fourth = w.push("main", "four").await;
    let scan = w.attach(&fourth, report("abcd", None)).await;
    assert_eq!(counts(&scan), [Some(4), Some(2), Some(0)]);
    let found = w.on_branch("?severity=low").await;
    let back = &found["findings"][0];
    assert_eq!(back["fingerprint"], "b".repeat(64));
    assert!(back["openedAt"].as_str().unwrap() > back["firstSeenAt"].as_str().unwrap());
    assert_eq!(back["openedCommit"], scan["commitSha"]);
    assert_eq!(back["closedAt"], Value::Null);

    // The same job sends its report again: what only the first one had was never there.
    let scan = w.attach(&fourth, report("a", None)).await;
    assert_eq!(counts(&scan), [Some(1), Some(0), Some(1)]);
    let closed = w.on_branch("?status=closed").await;
    assert_eq!(letters(&closed["findings"]), "bc");
    let scan = w.attach(&fourth, report("abcd", None)).await;
    assert_eq!(counts(&scan), [Some(4), Some(2), Some(0)]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_older_commit_run_again_leaves_the_branch_where_it_is(pool: sqlx::PgPool) {
    let w = World::start(pool).await;
    let first = w.push("main", "one").await;
    w.attach(&first, report("a", None)).await;
    let second = w.push("main", "two").await;
    w.attach(&second, report("b", None)).await;

    // The first job's report arrives again, after the second commit's.
    let late = w.attach(&first, report("ac", None)).await;
    assert_eq!(counts(&late), [Some(2), None, None]);
    assert_eq!(letters(&w.on_branch("").await["findings"]), "b");

    let result = json!({ "status": "success" });
    let route = format!("/runner/jobs/{}/result", first.job_id);
    common::http::post_ok(&w.client, w.app.addr, &w.runner, &route, &result).await;
    let route = format!("/pipelines/{}/rerun", first.pipeline_id);
    let again = post_empty(&w.client, w.app.addr, &w.admin, &route).await;
    assert!(
        again.status().is_success(),
        "{}",
        again.text().await.unwrap()
    );
    let again = w.claim().await;
    assert_ne!(again.pipeline_id, first.pipeline_id);
    w.attach(&again, report("a", None)).await;
    assert_eq!(letters(&w.on_branch("").await["findings"]), "b");

    // The last commit can be scanned again, and a tag is compared with nothing.
    let result = json!({ "status": "success" });
    let route = format!("/runner/jobs/{}/result", second.job_id);
    common::http::post_ok(&w.client, w.app.addr, &w.runner, &route, &result).await;
    let route = format!("/pipelines/{}/rerun", second.pipeline_id);
    post_empty(&w.client, w.app.addr, &w.admin, &route).await;
    let again = w.claim().await;
    let scan = w.attach(&again, report("bd", None)).await;
    assert_eq!(counts(&scan), [Some(2), Some(1), Some(0)]);
    git(&["tag", "v1"], &w.work).await;
    git(&["push", "-q", "origin", "v1"], &w.work).await;
    let tagged = w.claim().await;
    let scan = w.attach(&tagged, report("e", None)).await;
    assert_eq!(counts(&scan), [Some(1), None, None]);
    assert_eq!(letters(&w.on_branch("").await["findings"]), "bd");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_merge_request_is_told_what_it_brings(pool: sqlx::PgPool) {
    let w = World::start(pool).await;
    let main = w.push("main", "one").await;
    w.attach(&main, report("ab", None)).await;
    git(&["checkout", "-q", "-b", "feature"], &w.work).await;
    w.push("feature", "two").await;
    let route = format!("/repositories/{}/merge-requests", w.repo_id);
    let mr = json!({ "sourceBranch": "feature", "targetBranch": "main", "title": "Feature", "description": "" });
    let mr: Value = post_json(&w.client, w.app.addr, &w.admin, &route, &mr).await;
    let mr_id = mr["id"].as_str().unwrap().to_string();
    let route = format!("/merge-requests/{mr_id}/findings");
    assert_eq!(w.get(&route).await, json!([]));

    // It fixes `b` and brings `c`.
    let running = w.claim_in(mr["pipeline"]["id"].as_str().unwrap()).await;
    let scan = w.attach(&running, report("ac", None)).await;
    assert_eq!(counts(&scan), [Some(2), Some(1), Some(1)]);
    let brought = w.get(&route).await;
    assert_eq!(brought.as_array().unwrap().len(), 1);
    assert_eq!(brought[0]["commitSha"], mr["pipeline"]["commitSha"]);
    assert_eq!(letters(&brought[0]["findings"]), "c");
    assert_eq!(
        letters(&w.on_branch("").await["findings"]),
        "ab",
        "the target branch is left alone"
    );

    // What the target branch fixed since the pipeline started isn't the merge request's.
    let result = json!({ "status": "success" });
    let end = format!("/runner/jobs/{}/result", main.job_id);
    common::http::post_ok(&w.client, w.app.addr, &w.runner, &end, &result).await;
    let end = format!("/pipelines/{}/rerun", main.pipeline_id);
    post_empty(&w.client, w.app.addr, &w.admin, &end).await;
    let again = w.claim().await;
    w.attach(&again, report("d", None)).await;
    let scan = w.attach(&running, report("ac", None)).await;
    assert_eq!(counts(&scan), [Some(2), Some(1), Some(1)]);

    // The next commit of the merge request replaces what the first one brought.
    let started = w.push("feature", "three").await;
    let detail = w.get(&format!("/merge-requests/{mr_id}")).await;
    let next = detail["pipeline"]["id"].as_str().unwrap().to_string();
    let running = if started.pipeline_id == next {
        started
    } else {
        w.claim_in(&next).await
    };
    w.attach(&running, report("dcf", None)).await;
    let brought = w.get(&route).await;
    assert_eq!(brought.as_array().unwrap().len(), 1);
    assert_eq!(letters(&brought[0]["findings"]), "cf");
    assert_eq!(w.count("scan_findings").await, 2);
    assert_eq!(w.count("finding_rules").await, 1, "one wording, kept once");

    // Without a baseline to compare with, everything is listed and nothing is called new.
    sqlx::query("DELETE FROM finding_baselines")
        .execute(&w.app.pool)
        .await
        .unwrap();
    let scan = w.attach(&running, report("dcf", None)).await;
    assert_eq!(counts(&scan), [Some(3), None, None]);
    assert_eq!(letters(&w.get(&route).await[0]["findings"]), "cdf");

    create_user(&w.client, w.app.addr, &w.admin, "eve").await;
    let eve = login(&w.client, w.app.addr, "eve", USER_PASSWORD).await;
    for route in [
        route,
        format!("/repositories/{}/findings", w.repo_id),
        format!("/pipelines/{next}/scans"),
    ] {
        let refused = get(&w.client, w.app.addr, &eve, &route).await;
        assert_eq!(refused.status(), 404, "{route}");
    }
    let route = format!("/repositories/{}/findings?status=gone", w.repo_id);
    let refused = get(&w.client, w.app.addr, &w.admin, &route).await;
    assert_error(refused, 400, "unknown status 'gone': use open or closed").await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_is_past_its_time_is_deleted(pool: sqlx::PgPool) {
    let w = World::start(pool).await;
    let first = w.push("main", "one").await;
    w.attach(&first, report("ab", None)).await;
    let second = w.push("main", "two").await;
    w.attach(&second, report("a", None)).await;
    git(&["checkout", "-q", "-b", "feature"], &w.work).await;
    let other = w.push("feature", "three").await;
    w.attach(&other, report("ac", None)).await;
    let now = Utc::now();
    let findings = &w.app.state.findings;
    let day = Duration::days(1);

    assert_eq!(findings.sweep(now).await.unwrap(), 0);
    assert_eq!(findings.sweep(now + CLOSED_KEPT - day).await.unwrap(), 0);
    assert_eq!(findings.sweep(now + CLOSED_KEPT + day).await.unwrap(), 1);
    assert_eq!(w.count("findings WHERE closed_at IS NOT NULL").await, 0);
    assert_eq!(w.count("findings").await, 3, "time alone closes nothing");
    assert_eq!(findings.sweep(now + SCANS_KEPT + day).await.unwrap(), 3);

    // A branch nothing scans any more, while another one is.
    sqlx::query("UPDATE finding_baselines SET scanned_at = $1 WHERE branch = 'feature'")
        .bind(now - BASELINE_KEPT - day)
        .execute(&w.app.pool)
        .await
        .unwrap();
    findings.sweep(now).await.unwrap();
    assert_eq!(
        letters(&w.on_branch("?branch=feature").await["findings"]),
        ""
    );
    assert_eq!(letters(&w.on_branch("").await["findings"]), "a");

    let route = format!("/repositories/{}/merge-requests", w.repo_id);
    let mr = json!({ "sourceBranch": "feature", "targetBranch": "main", "title": "Feature", "description": "" });
    let mr: Value = post_json(&w.client, w.app.addr, &w.admin, &route, &mr).await;
    let running = w.claim_in(mr["pipeline"]["id"].as_str().unwrap()).await;
    w.attach(&running, report("ac", None)).await;
    findings.sweep(now + MERGED_KEPT + day).await.unwrap();
    assert_eq!(w.count("scan_findings").await, 1, "it is still open");
    let close = format!("/merge-requests/{}/close", mr["id"].as_str().unwrap());
    post_empty(&w.client, w.app.addr, &w.admin, &close).await;
    assert_eq!(
        findings.sweep(now + MERGED_KEPT + day).await.unwrap(),
        1,
        "what it brought"
    );
    sqlx::query("DELETE FROM finding_baselines")
        .execute(&w.app.pool)
        .await
        .unwrap();
    findings.sweep(now).await.unwrap();
    assert_eq!(w.count("finding_rules").await, 0);
}
