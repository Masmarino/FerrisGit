//! The types of an issue: their hierarchy, those a group or a repository defines, their fields, and what becomes of the
//! issues when one goes away.

mod common;

use common::http::{Api, add_collaborator, create_user, put};
use common::{ADMIN_PASSWORD, USER_PASSWORD};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

struct Setup {
    api: Api,
    jwt: String,
    /// `/repositories/<id>`.
    repository: String,
}

impl Setup {
    async fn new(pool: PgPool) -> Self {
        let api = Api::start(pool).await;
        let jwt = api.login("admin", ADMIN_PASSWORD).await;
        let mut setup = Self {
            api,
            jwt,
            repository: String::new(),
        };
        setup.repository = setup.new_repository("hello", None).await;
        setup
    }

    async fn new_repository(&self, name: &str, group: Option<&str>) -> String {
        let body = json!({ "name": name, "visibility": "public", "groupPath": group });
        let repository = self.api.post(&self.jwt, "/repositories", body).await;
        format!("/repositories/{}", repository["id"].as_str().unwrap())
    }

    async fn send(
        &self,
        jwt: &str,
        method: reqwest::Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let url = format!("http://{}/api{path}", self.api.addr);
        let response = self
            .api
            .client
            .request(method, url)
            .bearer_auth(jwt)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = response.status();
        (status, response.json().await.unwrap_or(Value::Null))
    }

    async fn open(&self, body: Value) -> (StatusCode, Value) {
        let mut issue = json!({ "title": "An issue", "description": "" });
        issue
            .as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());
        let path = format!("{}/issues", self.repository);
        self.send(&self.jwt, reqwest::Method::POST, &path, issue)
            .await
    }

    async fn set_parent(&self, jwt: &str, number: i32, parent: Option<i32>) -> (StatusCode, Value) {
        let response = put(
            &self.api.client,
            self.api.addr,
            jwt,
            &format!("{}/issues/{number}/parent", self.repository),
            &json!({ "parentNumber": parent }),
        )
        .await;
        (response.status(), response.json().await.unwrap())
    }

    async fn numbers(&self, query: &str) -> Vec<i64> {
        self.api
            .get(&self.jwt, &format!("{}/issues{query}", self.repository))
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|issue| issue["number"].as_i64().unwrap())
            .collect()
    }

    async fn types(&self, owner: &str) -> Value {
        self.api
            .get(&self.jwt, &format!("{owner}/issue-types"))
            .await
    }
}

fn incident() -> Value {
    json!({
        "name": "Incident",
        "icon": "flag",
        "color": "#dd5500",
        "level": "standard",
        "template": "## Impact\n",
        "fields": [
            { "name": "Severity", "kind": "select", "required": true, "options": ["Low", "High"] },
            { "name": "Seen on", "kind": "date" },
        ],
    })
}

fn find<'a>(types: &'a Value, key: &str) -> &'a Value {
    types
        .as_array()
        .unwrap()
        .iter()
        .find(|known| known["key"] == key)
        .unwrap_or_else(|| panic!("no type {key} in {types}"))
}

#[sqlx::test(migrations = "../../migrations")]
async fn issues_go_under_others_and_the_closed_ones_are_counted(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let (_, epic) = setup.open(json!({ "kind": "epic" })).await;
    assert_eq!(epic["type"]["level"], "epic");
    assert_eq!(epic["type"]["builtIn"], true);
    assert_eq!(epic["childProgress"], Value::Null);

    let (_, task) = setup.open(json!({ "parentNumber": 1 })).await;
    assert_eq!(task["kind"], "task", "the default type");
    assert_eq!(task["parent"], json!({ "number": 1, "title": "An issue" }));
    setup.open(json!({ "kind": "bug" })).await;
    let (status, attached) = setup.set_parent(&setup.jwt, 3, Some(1)).await;
    assert_eq!(
        (status, &attached["parent"]["number"]),
        (StatusCode::OK, &json!(1))
    );
    let (status, _) = setup
        .open(json!({ "kind": "subtask", "parentNumber": 2 }))
        .await;
    assert_eq!(status, StatusCode::OK);

    let close = format!("{}/issues/3/close", setup.repository);
    setup.api.post(&setup.jwt, &close, json!({})).await;
    let epic = setup
        .api
        .get(&setup.jwt, &format!("{}/issues/1", setup.repository))
        .await;
    assert_eq!(epic["childProgress"], json!({ "total": 2, "closed": 1 }));
    assert_eq!(setup.numbers("?parent=1").await, [2, 3]);
    assert_eq!(setup.numbers("?parent=1&kind=bug").await, [3]);
    assert_eq!(setup.numbers("?kind=subtask").await, [4]);

    let (_, out) = setup.set_parent(&setup.jwt, 2, None).await;
    assert_eq!(out["parent"], Value::Null);
    assert_eq!(setup.numbers("?parent=1").await, [3]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_the_hierarchy_refuses_says_why(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.open(json!({ "kind": "epic" })).await;
    setup.open(json!({ "parentNumber": 1 })).await;
    setup.open(json!({ "kind": "epic" })).await;

    let (status, body) = setup.set_parent(&setup.jwt, 3, Some(1)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "an epic can't be part of another issue");
    let (status, body) = setup.open(json!({ "kind": "subtask" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "a sub-task needs a parent issue");
    let (status, _) = setup.set_parent(&setup.jwt, 2, Some(99)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = setup.open(json!({ "kind": "story" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let edit = json!({ "title": "t", "description": "", "kind": "task", "milestoneId": null });
    let epic = format!("{}/issues/1", setup.repository);
    let (status, body) = setup
        .send(&setup.jwt, reqwest::Method::PATCH, &epic, edit.clone())
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // The other epic has nothing under it: it can become a sub-task.
    let mut subtask = edit;
    subtask["kind"] = json!("subtask");
    subtask["parentNumber"] = json!(2);
    let (status, body) = setup
        .send(
            &setup.jwt,
            reqwest::Method::PATCH,
            &format!("{}/issues/3", setup.repository),
            subtask,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["parent"]["number"], 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_repository_defines_a_type_with_fields(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let path = format!("{}/issue-types", setup.repository);
    let types = setup.api.post(&setup.jwt, &path, incident()).await;
    let created = find(&types, "incident");
    assert_eq!(created["origin"], "repository");
    assert_eq!(created["own"], true);
    assert_eq!(created["fields"][0]["key"], "severity");
    assert_eq!(created["fields"][1]["key"], "seen-on");

    let (status, body) = setup.open(json!({ "kind": "incident" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "the field \"Severity\" is required");
    let (status, body) = setup
        .open(json!({ "kind": "incident", "fields": { "severity": "Medium" } }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let fields = json!({ "severity": "High", "seen-on": "2027-01-01" });
    let (_, issue) = setup
        .open(json!({ "kind": "incident", "fields": fields }))
        .await;
    assert_eq!(issue["fields"], fields);
    assert_eq!(issue["type"]["name"], "Incident");
    assert_eq!(issue["type"]["builtIn"], false);

    // Renamed with its key, a field keeps its values; what isn't sent stays.
    let mut renamed = incident();
    renamed["name"] = json!("Outage");
    renamed["fields"] = json!([{ "key": "severity", "name": "Impact", "kind": "text" }]);
    let (status, types) = setup
        .send(
            &setup.jwt,
            reqwest::Method::PUT,
            &format!("{path}/incident"),
            renamed,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(find(&types, "incident")["issueCount"], 1);
    let edit =
        json!({ "title": "Edited", "description": "", "kind": "incident", "milestoneId": null });
    let (_, issue) = setup
        .send(
            &setup.jwt,
            reqwest::Method::PATCH,
            &format!("{}/issues/1", setup.repository),
            edit,
        )
        .await;
    assert_eq!(issue["type"]["name"], "Outage");
    assert_eq!(issue["fields"], json!({ "severity": "High" }));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_group_gives_its_types_to_the_repositories_under_it(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let group = setup
        .api
        .post(
            &setup.jwt,
            "/groups",
            json!({ "name": "team", "description": "" }),
        )
        .await;
    let group_id = group["id"].as_str().unwrap();
    let group = format!("/groups/{group_id}");
    let inside = setup.new_repository("inside", Some("team")).await;
    setup
        .api
        .post(&setup.jwt, &format!("{group}/issue-types"), incident())
        .await;

    let inherited = setup.types(&inside).await;
    let inherited = find(&inherited, "incident");
    assert_eq!(inherited["origin"], "group");
    assert_eq!(inherited["groupId"], group_id);
    assert_eq!(inherited["own"], false);
    let outside = setup.types(&setup.repository).await;
    assert!(!outside.to_string().contains("incident"));

    let issue = json!({
        "title": "Down", "description": "", "kind": "incident", "fields": { "severity": "High" },
    });
    setup
        .api
        .post(&setup.jwt, &format!("{inside}/issues"), issue)
        .await;
    assert_eq!(
        find(&setup.types(&group).await, "incident")["issueCount"],
        1
    );

    // Its issues need another type before it can go.
    let path = format!("{group}/issue-types/incident");
    let (status, _) = setup
        .send(&setup.jwt, reqwest::Method::DELETE, &path, Value::Null)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, types) = setup
        .send(
            &setup.jwt,
            reqwest::Method::DELETE,
            &format!("{path}?replacement=bug"),
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(find(&types, "bug")["issueCount"], 1);
    let converted = setup
        .api
        .get(&setup.jwt, &format!("{inside}/issues/1"))
        .await;
    assert_eq!(converted["kind"], "bug");
    assert_eq!(converted["fields"], json!({}));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_scheme_orders_disables_and_chooses_the_default(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.open(json!({ "kind": "feature" })).await;
    let path = format!("{}/issue-type-scheme", setup.repository);
    let scheme = |disabled: Value, default_key: &str| {
        json!({
            "order": ["bug", "epic", "task", "subtask", "feature"],
            "disabled": disabled,
            "defaultKey": default_key,
        })
    };
    let set = async |body| {
        setup
            .send(&setup.jwt, reqwest::Method::PUT, &path, body)
            .await
    };
    let (status, _) = set(scheme(json!(["feature"]), "feature")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a disabled default");
    let (status, types) = set(scheme(json!(["feature"]), "bug")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(types[1]["key"], "epic");
    assert_eq!(find(&types, "bug")["isDefault"], true);
    assert_eq!(find(&types, "feature")["enabled"], false);

    let (_, issue) = setup.open(json!({})).await;
    assert_eq!(issue["kind"], "bug");
    let (status, _) = setup.open(json!({ "kind": "feature" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        setup.numbers("?kind=feature").await,
        [1],
        "it keeps its type"
    );

    let (_, types) = setup
        .send(&setup.jwt, reqwest::Method::DELETE, &path, Value::Null)
        .await;
    assert_eq!(find(&types, "task")["isDefault"], true);
    assert_eq!(find(&types, "feature")["enabled"], true);
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_a_maintainer_changes_the_types(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let id = setup.repository.trim_start_matches("/repositories/");
    for (username, role) in [("reader", "reader"), ("writer", "contributor")] {
        create_user(&setup.api.client, setup.api.addr, &setup.jwt, username).await;
        add_collaborator(
            &setup.api.client,
            setup.api.addr,
            &setup.jwt,
            id,
            username,
            role,
        )
        .await;
        let jwt = setup.api.login(username, USER_PASSWORD).await;
        let types = format!("{}/issue-types", setup.repository);
        assert_eq!(setup.api.get_status(&jwt, &types).await, StatusCode::OK);
        for (method, path) in [
            (reqwest::Method::POST, types.clone()),
            (reqwest::Method::PUT, format!("{types}/bug")),
        ] {
            let (status, _) = setup.send(&jwt, method, &path, incident()).await;
            assert!(status.is_client_error(), "{username} {path}: {status}");
        }
        let (status, _) = setup
            .send(
                &jwt,
                reqwest::Method::PUT,
                &format!("{}/issue-type-scheme", setup.repository),
                json!({ "order": [] }),
            )
            .await;
        assert!(status.is_client_error(), "{username}: {status}");
    }
    assert!(
        !setup
            .types(&setup.repository)
            .await
            .to_string()
            .contains("incident")
    );
}
