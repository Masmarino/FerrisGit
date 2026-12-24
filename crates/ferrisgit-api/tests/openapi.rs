//! What the types can't check of the OpenAPI description: that it holds together, and that the routes whose signature
//! doesn't say what they take or answer say it themselves.

use std::collections::BTreeSet;

use ferrisgit_api::routes::api_description;
use serde_json::{Value, json};

/// Every operation, with its route for the messages.
fn operations(description: &Value) -> Vec<(String, &Value)> {
    description["paths"]
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(path, methods)| {
            methods
                .as_object()
                .unwrap()
                .iter()
                .map(move |(method, operation)| (format!("{method} {path}"), operation))
        })
        .collect()
}

fn references<'a>(node: &'a Value, found: &mut BTreeSet<&'a str>) {
    match node {
        Value::Object(fields) => {
            if let Some(target) = fields.get("$ref").and_then(Value::as_str) {
                found.insert(target);
            }
            fields.values().for_each(|field| references(field, found));
        }
        Value::Array(items) => items.iter().for_each(|item| references(item, found)),
        _ => {}
    }
}

#[test]
fn every_reference_leads_to_a_schema_and_every_schema_is_used() {
    let description = api_description();
    let mut used = BTreeSet::new();
    references(&description, &mut used);

    for target in &used {
        let pointer = target.strip_prefix('#').unwrap();
        assert!(
            description.pointer(pointer).is_some(),
            "{target} is missing"
        );
    }
    for name in description["components"]["schemas"]
        .as_object()
        .unwrap()
        .keys()
    {
        assert!(
            used.contains(format!("#/components/schemas/{name}").as_str()),
            "{name} is described but never used"
        );
    }
}

/// schemars tells two types of the same name apart with a number, which would be the public name of one of them: give it
/// a better one with `#[schemars(rename = "…")]`.
#[test]
fn no_two_types_share_a_name() {
    let description = api_description();
    let numbered: Vec<_> = description["components"]["schemas"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|name| {
            name.trim_end_matches("Input")
                .ends_with(|c: char| c.is_ascii_digit())
        })
        .collect();
    assert!(numbered.is_empty(), "{numbered:?}");
}

#[test]
fn every_operation_has_an_id_of_its_own_its_parameters_and_an_answer() {
    let description = api_description();
    let mut ids = BTreeSet::new();
    for (route, operation) in operations(&description) {
        let id = operation["operationId"].as_str().unwrap();
        assert!(ids.insert(id), "{route}: another operation is called {id}");
        assert!(
            !operation["summary"].as_str().unwrap().is_empty(),
            "{route}"
        );

        let in_path: BTreeSet<&str> = route
            .split('/')
            .filter_map(|segment| segment.strip_prefix('{')?.strip_suffix('}'))
            .collect();
        let described: BTreeSet<&str> = operation["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|parameter| parameter["in"] == "path")
            .map(|parameter| parameter["name"].as_str().unwrap())
            .collect();
        assert_eq!(described, in_path, "{route}");

        // A handler that answers a `Response` has to say what is in it, with `.answers_file(…)` and the like.
        let answers = operation["responses"].as_object().unwrap();
        assert!(
            answers.keys().any(|status| status.starts_with('2')),
            "{route}: no answer is described"
        );
    }
}

/// The routes that take a file say so where they are declared: their signature only has a `Body` or a `Multipart`.
#[test]
fn a_route_that_takes_something_says_what() {
    let description = api_description();
    let operation = |route: &str, method: &str| description["paths"][route][method].clone();

    let asset = operation(
        "/api/repositories/{repository_id}/releases/{tag_name}/assets",
        "post",
    );
    assert_eq!(
        asset["requestBody"]["content"]["multipart/form-data"]["schema"]["required"],
        json!(["file"])
    );
    let artifacts = operation("/api/runner/jobs/{id}/artifacts", "post");
    assert!(artifacts["requestBody"]["content"]["application/gzip"].is_object());
    assert_eq!(
        artifacts["security"],
        json!([{ "runnerToken": [] }, { "jobToken": [] }])
    );
    let claim = operation("/api/runner/jobs/claim", "post");
    assert_eq!(claim["requestBody"]["required"], json!(false));
    assert!(claim["responses"]["200"]["content"].is_object());
    assert!(claim["responses"]["204"].is_object());
}

#[test]
fn who_may_call_a_route_comes_from_its_handler_and_its_scopes() {
    let description = api_description();
    let security =
        |route: &str, method: &str| description["paths"][route][method]["security"].clone();

    assert_eq!(security("/api/version", "get"), json!([]));
    assert_eq!(security("/api/openapi.json", "get"), json!([]));
    assert_eq!(
        security("/api/access-tokens", "post"),
        json!([{ "session": [] }])
    );
    assert_eq!(
        security("/api/repositories/{repository_id}/issues", "post"),
        json!([{ "session": [] }, { "accessToken": ["issues:write"] }])
    );
    assert_eq!(
        security("/api/admin/users", "get"),
        json!([{ "session": [] }, { "accessToken": ["admin:read"] }])
    );
    assert_eq!(
        description["paths"]["/api/admin/users"]["get"]["description"],
        "For administrators only."
    );
}

#[test]
fn a_field_with_a_default_may_be_left_out_of_a_request_but_not_of_an_answer() {
    let description = api_description();
    let schemas = &description["components"]["schemas"];
    let required = |name: &str| schemas[name]["required"].as_array().map_or(0, Vec::len);

    assert!(
        schemas["PipelineDraftJobInput"].is_object(),
        "read and written differently"
    );
    assert!(required("PipelineDraftJobInput") < required("PipelineDraftJob"));
}
