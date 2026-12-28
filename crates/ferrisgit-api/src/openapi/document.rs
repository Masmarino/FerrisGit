//! Puts the described routes together into an OpenAPI 3.1 document.

use std::collections::BTreeSet;

use axum::http::Method;
use schemars::Schema;
use serde_json::{Map, Value, json};

use super::Endpoint;
use super::describe::{Access, Operation, Schemas};
use crate::token_scopes::{TokenAccess, required_access};

const SCHEMAS: &str = "#/components/schemas/";

const DESCRIPTION: &str = "The REST API of a FerrisGit instance, the one its web interface uses. It carries no version: \
     what changes from one release to the next is in the changelog.\n\n\
     An error is answered with `{\"error\": \"…\"}`, except for a body that is not the JSON a route expects, whose 400, \
     415 or 422 may be plain text.\n\n\
     Git over HTTP (`/<path>.git`) and the health probes are not described here.";

/// `routes` are below `/api`.
pub fn document(routes: &[(&'static str, Endpoint)]) -> Value {
    let mut schemas = Schemas::new();
    let mut paths = Map::new();
    let mut tags = BTreeSet::new();
    for (path, endpoint) in routes {
        let mut operation = Operation::default();
        for describe in &endpoint.describe {
            describe(&mut operation, &mut schemas);
        }
        let template = format!("/api{path}");
        let modules = modules_of(endpoint.handler);
        // A handler of `routes` itself speaks for the whole instance.
        let tag = match modules.as_slice() {
            [_] => "instance".to_string(),
            [module, ..] => module.replace('_', "-"),
            [] => unreachable!("a handler has a name"),
        };
        let mut described = json!({
            "operationId": modules.join("_"),
            "tags": [tag],
            "summary": endpoint.summary,
            "parameters": parameters(&template, &operation),
            "responses": answers(&operation),
            "security": security(&endpoint.method, &template, &operation),
        });
        if operation.admin {
            described["description"] = json!("For administrators only.");
        }
        if let Some(body) = operation.body {
            described["requestBody"] = body;
        }
        tags.insert(tag);
        paths
            .entry(template.replace("{*", "{"))
            .or_insert_with(|| json!({}))[endpoint.method.as_str().to_ascii_lowercase()] =
            described;
    }

    let mut paths = Value::Object(paths);
    let definitions = definitions(schemas, &mut paths);
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "FerrisGit",
            "version": env!("CARGO_PKG_VERSION"),
            "description": DESCRIPTION,
        },
        // The instance that serves the document.
        "servers": [{ "url": "/" }],
        "tags": tags.iter().map(|name| json!({ "name": name })).collect::<Vec<_>>(),
        "paths": paths,
        "components": {
            "schemas": definitions,
            "responses": { "Error": {
                "description": "The request was refused or failed",
                "content": { "application/json": { "schema": {
                    "type": "object",
                    "properties": { "error": { "type": "string" } },
                    "required": ["error"],
                } } },
            } },
            "securitySchemes": {
                "session": bearer("The token a sign-in returns."),
                "accessToken": bearer(
                    "An access token of the account (`fga_…`). It has to hold every scope the route lists.",
                ),
                "runnerToken": bearer("The token a runner got when it was registered."),
                "jobToken": bearer("The `CI_JOB_TOKEN` of a running CI job, for that job only."),
            },
        },
    })
}

fn bearer(description: &str) -> Value {
    json!({ "type": "http", "scheme": "bearer", "description": description })
}

/// `ferrisgit_api::routes::runners::of_group::list` gives `runners`, `of_group` and `list`. A module and its handler of
/// the same name count for one.
fn modules_of(handler: &'static str) -> Vec<&'static str> {
    let inside = handler
        .split_once("::routes::")
        .map_or(handler, |(_, inside)| inside);
    let mut modules: Vec<&str> = inside.split("::").collect();
    modules.dedup();
    modules
}

/// The names between braces, with those that also match the slashes that follow (`{*path}`).
fn names_in(template: &str) -> impl Iterator<Item = (&str, bool)> {
    template.split('/').filter_map(|segment| {
        let name = segment.strip_prefix('{')?.strip_suffix('}')?;
        Some(match name.strip_prefix('*') {
            Some(name) => (name, true),
            None => (name, false),
        })
    })
}

fn parameters(template: &str, operation: &Operation) -> Vec<Value> {
    let mut parameters: Vec<Value> = names_in(template)
        .zip(&operation.path)
        .map(|((name, slashes), schema)| {
            let mut parameter =
                json!({ "name": name, "in": "path", "required": true, "schema": schema });
            if slashes {
                parameter["description"] = json!("May contain slashes.");
            }
            parameter
        })
        .collect();
    let Some(query) = operation.query.as_ref().and_then(Schema::as_object) else {
        return parameters;
    };
    let required = query.get("required").and_then(Value::as_array);
    for (name, schema) in query
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let mut schema = without_null(schema.clone());
        let description = schema
            .as_object_mut()
            .and_then(|schema| schema.remove("description"));
        let mut parameter = json!({
            "name": name,
            "in": "query",
            "required": required.is_some_and(|required| required.iter().any(|r| r == name)),
            "schema": schema,
        });
        if let Some(description) = description {
            parameter["description"] = description;
        }
        parameters.push(parameter);
    }
    parameters
}

/// A query string has no `null`: an optional parameter is left out.
fn without_null(mut schema: Value) -> Value {
    if let Some(kinds) = schema.get_mut("type")
        && let Some(kind) = kinds
            .as_array()
            .and_then(|kinds| kinds.iter().find(|kind| *kind != "null"))
            .cloned()
    {
        *kinds = kind;
    }
    if schema.get("default").is_some_and(Value::is_null)
        && let Some(schema) = schema.as_object_mut()
    {
        schema.remove("default");
    }
    schema
}

fn answers(operation: &Operation) -> Value {
    let mut answers: Map<String, Value> = operation
        .answers
        .iter()
        .map(|(status, answer)| (status.to_string(), answer.clone()))
        .collect();
    answers.insert(
        "default".to_string(),
        json!({ "$ref": "#/components/responses/Error" }),
    );
    Value::Object(answers)
}

/// Any one of these opens the route; none at all when anyone may call it.
fn security(method: &Method, template: &str, operation: &Operation) -> Vec<Value> {
    operation
        .access
        .iter()
        .flat_map(|access| match access {
            Access::Anyone => vec![],
            Access::Runner => vec![json!({ "runnerToken": [] })],
            Access::Job => vec![json!({ "jobToken": [] })],
            Access::Account => {
                let session = json!({ "session": [] });
                match required_access(method, template) {
                    TokenAccess::SessionOnly => vec![session],
                    TokenAccess::AnyToken => vec![session, json!({ "accessToken": [] })],
                    TokenAccess::Requires(scopes) => {
                        let scopes: Vec<String> = scopes.iter().map(ToString::to_string).collect();
                        vec![session, json!({ "accessToken": scopes })]
                    }
                }
            }
        })
        .collect()
}

/// The schemas of the requests and of the answers under one roof. A type that is read and written differently gets two:
/// the one of the requests is renamed `…Input`, and so are those that lead to it.
fn definitions(schemas: Schemas, paths: &mut Value) -> Map<String, Value> {
    let Schemas {
        mut requests,
        mut answers,
    } = schemas;
    let mut requests = requests.take_definitions(true);
    let mut definitions = answers.take_definitions(true);

    let mut renamed: BTreeSet<String> = BTreeSet::new();
    loop {
        let found: Vec<String> = requests
            .iter()
            .filter(|(name, schema)| {
                !renamed.contains(*name)
                    && definitions
                        .get(*name)
                        .is_some_and(|answer| answer != *schema || refers_to_any(schema, &renamed))
            })
            .map(|(name, _)| name.clone())
            .collect();
        if found.is_empty() {
            break;
        }
        renamed.extend(found);
    }

    let inputs: Vec<(String, Value)> = std::mem::take(&mut requests)
        .into_iter()
        .map(|(name, mut schema)| {
            rename_references(&mut schema, &renamed);
            let name = if renamed.contains(&name) {
                format!("{name}Input")
            } else {
                name
            };
            (name, schema)
        })
        .collect();
    definitions.extend(inputs);
    for operation in paths
        .as_object_mut()
        .into_iter()
        .flat_map(|paths| paths.values_mut())
        .filter_map(Value::as_object_mut)
        .flat_map(|methods| methods.values_mut())
    {
        for part in ["parameters", "requestBody"] {
            if let Some(part) = operation.get_mut(part) {
                rename_references(part, &renamed);
            }
        }
    }
    definitions
}

/// The name of the schema a `$ref` points to.
fn referred(node: &Value) -> Option<&str> {
    node.get("$ref")?.as_str()?.strip_prefix(SCHEMAS)
}

fn refers_to_any(node: &Value, names: &BTreeSet<String>) -> bool {
    referred(node).is_some_and(|name| names.contains(name))
        || match node {
            Value::Object(fields) => fields.values().any(|field| refers_to_any(field, names)),
            Value::Array(items) => items.iter().any(|item| refers_to_any(item, names)),
            _ => false,
        }
}

fn rename_references(node: &mut Value, names: &BTreeSet<String>) {
    if let Some(name) = referred(node).filter(|name| names.contains(*name)) {
        node["$ref"] = json!(format!("{SCHEMAS}{name}Input"));
    }
    match node {
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|field| rename_references(field, names)),
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| rename_references(item, names)),
        _ => {}
    }
}
