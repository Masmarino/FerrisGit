use serde_json::{Map, Value, json};

use crate::cli::{IssueCommand, StateFilter};
use crate::client::Client;
use crate::context::{Context, Repo};
use crate::error::{CliError, Result};
use crate::model::{
    Collaborator, Comment, Issue, IssueType, Label, Milestone, UserSearch, username,
};
use crate::output::{clean, clean_keeping_lines, required};

fn matches_state(issue: &Issue, state: StateFilter) -> bool {
    match state {
        StateFilter::All => true,
        StateFilter::Open => issue.status != "done",
        // An issue has no merged state, so that filter reads as closed too.
        StateFilter::Closed | StateFilter::Merged => issue.status == "done",
    }
}

pub async fn run(context: &Context, command: IssueCommand) -> Result<()> {
    let (client, repo) = context.repo().await?;
    let client = &client;
    let repo = &repo;
    match command {
        IssueCommand::List {
            state,
            label,
            assignee,
            kind,
            parent,
        } => {
            let kind = match kind {
                Some(wanted) => Some(find_type(&known_types(client, repo).await?, &wanted)?),
                None => None,
            };
            let issues: Vec<Issue> = client.get_every_page(&repo.route("/issues")).await?;
            let issues: Vec<Issue> = issues
                .into_iter()
                .filter(|issue| matches_state(issue, state))
                .filter(|issue| kind.as_ref().is_none_or(|wanted| &issue.kind == wanted))
                .filter(|issue| {
                    parent.is_none_or(|wanted| {
                        issue.parent.as_ref().is_some_and(|p| p.number == wanted)
                    })
                })
                .filter(|issue| {
                    label
                        .iter()
                        .all(|wanted| issue.labels.iter().any(|l| &l.name == wanted))
                })
                .filter(|issue| {
                    assignee.as_ref().is_none_or(|wanted| {
                        issue
                            .assignee
                            .as_ref()
                            .is_some_and(|a| &a.username == wanted)
                    })
                })
                .collect();
            context.out.result(&issues, || {
                let rows: Vec<Vec<String>> = issues
                    .iter()
                    .map(|issue| {
                        vec![
                            format!("#{}", issue.number),
                            issue.status.clone(),
                            type_name(issue),
                            username(&issue.assignee),
                            issue.title.clone(),
                        ]
                    })
                    .collect();
                context.out.table(&rows);
            })
        }
        IssueCommand::View { number, comments } => {
            let issue: Issue = get_issue(client, repo, number).await?;
            let listed: Vec<Comment> = if comments {
                client
                    .get(&repo.route(&format!("/issues/{number}/comments")))
                    .await?
            } else {
                vec![]
            };
            if context.out.wants_json() {
                let mut value =
                    serde_json::to_value(&issue).map_err(|e| CliError::Other(e.to_string()))?;
                if comments {
                    value["comments"] = serde_json::to_value(&listed)
                        .map_err(|e| CliError::Other(e.to_string()))?;
                }
                return context.out.print_json(&value);
            }
            print_issue(context, &issue);
            print_comments(context, &listed);
            Ok(())
        }
        IssueCommand::Create {
            title,
            body,
            kind,
            parent,
            field,
        } => {
            let title = required(title, "--title", "Title")?;
            let description = body.read()?.unwrap_or_default();
            let types = known_types(client, repo).await?;
            let kind = match kind {
                Some(wanted) => find_type(&types, &wanted)?,
                None => types
                    .iter()
                    .find(|known| known.is_default)
                    .map_or_else(|| "task".to_string(), |known| known.key.clone()),
            };
            let fields = entered_fields(&types, &kind, &Map::new(), &field)?;
            let issue: Issue = client
                .post(
                    &repo.route("/issues"),
                    &json!({
                        "title": title,
                        "description": description,
                        "kind": kind,
                        "parentNumber": parent,
                        "fields": fields,
                    }),
                )
                .await?;
            finished(context, &issue, "Opened")
        }
        IssueCommand::Edit {
            number,
            title,
            body,
            kind,
            parent,
            field,
            status,
        } => {
            let new_body = body.read()?;
            let replaces = title.is_some()
                || new_body.is_some()
                || kind.is_some()
                || parent.is_some()
                || !field.is_empty();
            if !replaces && status.is_none() {
                return Err(CliError::Usage(
                    "nothing to change: give --title, --body, --kind, --parent, --field or --status"
                        .to_string(),
                ));
            }
            let mut issue = get_issue(client, repo, number).await?;
            if replaces {
                let mut changes = Map::new();
                if let Some(title) = title {
                    changes.insert("title".to_string(), json!(title));
                }
                if let Some(description) = new_body {
                    changes.insert("description".to_string(), json!(description));
                }
                if let Some(parent) = parent {
                    changes.insert("parentNumber".to_string(), json!(parent));
                }
                if kind.is_some() || !field.is_empty() {
                    let types = known_types(client, repo).await?;
                    let key = match kind {
                        Some(wanted) => find_type(&types, &wanted)?,
                        None => issue.kind.clone(),
                    };
                    if !field.is_empty() {
                        let fields = entered_fields(&types, &key, &issue.fields, &field)?;
                        changes.insert("fields".to_string(), json!(fields));
                    }
                    changes.insert("kind".to_string(), json!(key));
                }
                issue = replace_fields(client, repo, &issue, changes).await?;
            }
            if let Some(status) = status {
                issue = client
                    .patch(
                        &repo.route(&format!("/issues/{number}/status")),
                        &json!({ "status": status.as_str() }),
                    )
                    .await?;
            }
            finished(context, &issue, "Updated")
        }
        IssueCommand::Comment { number, body } => {
            let text = required(body.read()?, "--body or --body-file", "Comment")?;
            let comment: Comment = client
                .post(
                    &repo.route(&format!("/issues/{number}/comments")),
                    &json!({ "body": text }),
                )
                .await?;
            context.out.message(&format!("Commented on #{number}."));
            context.out.result(&comment, || {})
        }
        IssueCommand::Close { number } => {
            let issue: Issue = client
                .post(&repo.route(&format!("/issues/{number}/close")), &json!({}))
                .await?;
            finished(context, &issue, "Closed")
        }
        IssueCommand::Reopen { number } => {
            let issue: Issue = client
                .post(&repo.route(&format!("/issues/{number}/reopen")), &json!({}))
                .await?;
            finished(context, &issue, "Reopened")
        }
        IssueCommand::Assign {
            number,
            username,
            unassign: _,
        } => {
            let assignee_id = match username {
                Some(username) => Some(user_id(client, repo, &username).await?),
                None => None,
            };
            let issue: Issue = client
                .post(
                    &repo.route(&format!("/issues/{number}/assign")),
                    &json!({ "assigneeId": assignee_id }),
                )
                .await?;
            finished(context, &issue, "Updated")
        }
        IssueCommand::Labels {
            number,
            add,
            remove,
        } => {
            if add.is_empty() && remove.is_empty() {
                return Err(CliError::Usage(
                    "nothing to change: give --add or --remove".to_string(),
                ));
            }
            let issue = get_issue(client, repo, number).await?;
            let known = known_labels(client, repo).await?;
            let mut ids: Vec<String> = issue
                .labels
                .iter()
                .filter(|label| !remove.contains(&label.name))
                .map(|label| label.id.clone())
                .collect();
            for name in &add {
                let label = known
                    .iter()
                    .find(|label| &label.name == name)
                    .ok_or_else(|| CliError::NotFound(format!("no label named {name}")))?;
                if !ids.contains(&label.id) {
                    ids.push(label.id.clone());
                }
            }
            let labels: Vec<Label> = client
                .put(
                    &repo.route(&format!("/issues/{number}/labels")),
                    &json!({ "labelIds": ids }),
                )
                .await?;
            context
                .out
                .message(&format!("Updated the labels of #{number}."));
            context.out.result(&labels, || {
                let names: Vec<&str> = labels.iter().map(|l| l.name.as_str()).collect();
                context.out.line(&clean(&names.join(", ")));
            })
        }
        IssueCommand::Types => {
            let types = known_types(client, repo).await?;
            context.out.result(&types, || {
                let rows: Vec<Vec<String>> = types
                    .iter()
                    .map(|known| {
                        let fields: Vec<String> = known.fields.iter().map(describe_field).collect();
                        vec![
                            known.key.clone(),
                            clean(&known.name),
                            known.level.clone(),
                            match (known.is_default, known.enabled) {
                                (true, _) => "default",
                                (false, true) => "",
                                (false, false) => "not offered",
                            }
                            .to_string(),
                            clean(&fields.join(", ")),
                        ]
                    })
                    .collect();
                context.out.table(&rows);
            })
        }
        IssueCommand::Parent {
            number,
            parent,
            clear: _,
        } => {
            let issue: Issue = client
                .put(
                    &repo.route(&format!("/issues/{number}/parent")),
                    &json!({ "parentNumber": parent }),
                )
                .await?;
            finished(context, &issue, "Updated")
        }
        IssueCommand::Milestone {
            number,
            title,
            clear: _,
        } => {
            let milestone_id = match title {
                Some(title) => Some(milestone_id(client, repo, &title).await?),
                None => None,
            };
            let issue = get_issue(client, repo, number).await?;
            let changes = Map::from_iter([("milestoneId".to_string(), json!(milestone_id))]);
            let issue = replace_fields(client, repo, &issue, changes).await?;
            finished(context, &issue, "Updated")
        }
    }
}

fn finished(context: &Context, issue: &Issue, verb: &str) -> Result<()> {
    context.out.message(&format!("{verb} #{}.", issue.number));
    context.out.result(issue, || {})
}

async fn get_issue(client: &Client, repo: &Repo, number: i64) -> Result<Issue> {
    client.get(&repo.route(&format!("/issues/{number}"))).await
}

/// The route replaces every field, a missing one being a 400 and a null clearing the milestone, so what isn't changing has
/// to be sent back as it was.
async fn replace_fields(
    client: &Client,
    repo: &Repo,
    issue: &Issue,
    changes: Map<String, Value>,
) -> Result<Issue> {
    let mut body = json!({
        "title": issue.title,
        "description": issue.description,
        "kind": issue.kind,
        "milestoneId": issue.milestone_id,
    });
    if let Some(body) = body.as_object_mut() {
        body.extend(changes);
    }
    client
        .patch(&repo.route(&format!("/issues/{}", issue.number)), &body)
        .await
}

fn type_name(issue: &Issue) -> String {
    issue
        .issue_type
        .as_ref()
        .map_or_else(|| issue.kind.clone(), |known| clean(&known.name))
}

/// None from a server older than 0.3.0, where the types are fixed.
async fn known_types(client: &Client, repo: &Repo) -> Result<Vec<IssueType>> {
    match client.get(&repo.route("/issue-types")).await {
        Err(CliError::NotFound(_)) => Ok(vec![]),
        types => types,
    }
}

/// The key of a type given by its key or its name.
fn find_type(types: &[IssueType], wanted: &str) -> Result<String> {
    if types.is_empty() {
        return Ok(wanted.to_string());
    }
    types
        .iter()
        .find(|known| known.key == wanted)
        .or_else(|| {
            types
                .iter()
                .find(|known| known.name.to_lowercase() == wanted.to_lowercase())
        })
        .map(|known| known.key.clone())
        .ok_or_else(|| {
            let keys: Vec<&str> = types.iter().map(|known| known.key.as_str()).collect();
            CliError::Usage(format!(
                "no issue type {wanted}. There are: {}",
                keys.join(", ")
            ))
        })
}

fn describe_field(field: &crate::model::IssueField) -> String {
    let kind = if field.options.is_empty() {
        field.kind.clone()
    } else {
        field.options.join("|")
    };
    let required = if field.required { ", required" } else { "" };
    format!("{} ({kind}{required})", field.name)
}

/// What the issue has in the fields of this type, with what was given as NAME=VALUE on top.
fn entered_fields(
    types: &[IssueType],
    key: &str,
    current: &Map<String, Value>,
    given: &[String],
) -> Result<Map<String, Value>> {
    let known = types
        .iter()
        .find(|known| known.key == key)
        .map_or(&[][..], |known| &known.fields);
    let mut values: Map<String, Value> = current
        .iter()
        .filter(|(key, _)| known.iter().any(|field| &field.key == *key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    for entry in given {
        let (name, text) = entry
            .split_once('=')
            .ok_or_else(|| CliError::Usage(format!("--field takes NAME=VALUE, not {entry}")))?;
        let field = known
            .iter()
            .find(|field| field.key == name || field.name.to_lowercase() == name.to_lowercase())
            .ok_or_else(|| CliError::Usage(format!("the type {key} has no field {name}")))?;
        let value = match field.kind.as_str() {
            _ if text.is_empty() => Some(Value::Null),
            "number" => text.parse::<serde_json::Number>().map(Value::Number).ok(),
            "checkbox" => text.parse().map(Value::Bool).ok(),
            _ => Some(json!(text)),
        }
        .ok_or_else(|| CliError::Usage(format!("{name} takes a {}, not {text}", field.kind)))?;
        values.insert(field.key.clone(), value);
    }
    Ok(values)
}

/// An issue can take labels from its repository and from the groups above it.
async fn known_labels(client: &Client, repo: &Repo) -> Result<Vec<Label>> {
    let mut labels: Vec<Label> = client.get(&repo.route("/labels")).await?;
    for group in &repo.groups {
        let inherited: Vec<Label> = client.get(&format!("/groups/{group}/labels")).await?;
        labels.extend(inherited);
    }
    Ok(labels)
}

async fn milestone_id(client: &Client, repo: &Repo, title: &str) -> Result<String> {
    let mut milestones: Vec<Milestone> = client.get(&repo.route("/milestones")).await?;
    for group in &repo.groups {
        let inherited: Vec<Milestone> = client.get(&format!("/groups/{group}/milestones")).await?;
        milestones.extend(inherited);
    }
    milestones
        .into_iter()
        .find(|milestone| milestone.title == title)
        .map(|milestone| milestone.id)
        .ok_or_else(|| CliError::NotFound(format!("no milestone titled {title}")))
}

/// A username to its id. Collaborators first, since that only takes a scope this command already needs to be useful. Group
/// members aren't among them, so the search covers those, when the token's scopes allow it.
async fn user_id(client: &Client, repo: &Repo, username: &str) -> Result<String> {
    if let Ok(collaborators) = client
        .get::<Vec<Collaborator>>(&repo.route("/collaborators"))
        .await
        && let Some(found) = collaborators.iter().find(|c| c.username == username)
    {
        return Ok(found.user_id.clone());
    }
    let encoded: String = url::form_urlencoded::byte_serialize(username.as_bytes()).collect();
    let results: UserSearch = client.get(&format!("/search?q={encoded}")).await?;
    results
        .users
        .into_iter()
        .find(|user| user.username == username)
        .map(|user| user.id)
        .ok_or_else(|| CliError::NotFound(format!("no user named {username}")))
}

fn print_issue(context: &Context, issue: &Issue) {
    let labels: Vec<&str> = issue.labels.iter().map(|l| l.name.as_str()).collect();
    context.out.line(
        &context
            .out
            .paint("1", &format!("#{} {}", issue.number, clean(&issue.title))),
    );
    let mut rows = vec![
        vec!["status".to_string(), issue.status.clone()],
        vec!["type".to_string(), type_name(issue)],
        vec!["author".to_string(), username(&issue.author)],
        vec!["assignee".to_string(), username(&issue.assignee)],
        vec!["labels".to_string(), labels.join(", ")],
        vec!["comments".to_string(), issue.comment_count.to_string()],
    ];
    if let Some(parent) = &issue.parent {
        rows.push(vec![
            "parent".to_string(),
            format!("#{} {}", parent.number, clean(&parent.title)),
        ]);
    }
    if let Some(progress) = &issue.child_progress {
        rows.push(vec![
            "issues".to_string(),
            format!("{} of {} closed", progress.closed, progress.total),
        ]);
    }
    for (key, value) in &issue.fields {
        let text = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_string);
        rows.push(vec![clean(key), clean(&text)]);
    }
    context.out.table(&rows);
    if !issue.description.is_empty() {
        context.out.line("");
        context.out.line(&clean_keeping_lines(&issue.description));
    }
}

fn print_comments(context: &Context, comments: &[Comment]) {
    for comment in comments {
        context.out.line("");
        context.out.line(&context.out.paint(
            "2",
            &format!(
                "{} on {}",
                clean(&username(&comment.author)),
                comment.created_at
            ),
        ));
        context.out.line(&clean_keeping_lines(&comment.body));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue_with_status(status: &str) -> Issue {
        Issue {
            id: "i".to_string(),
            number: 1,
            title: "t".to_string(),
            description: String::new(),
            status: status.to_string(),
            kind: "bug".to_string(),
            issue_type: None,
            parent: None,
            child_progress: None,
            fields: Map::new(),
            milestone_id: None,
            author: None,
            assignee: None,
            labels: vec![],
            comment_count: 0,
            created_at: String::new(),
            closed_at: None,
        }
    }

    #[test]
    fn open_is_every_status_but_done() {
        for status in ["todo", "in_progress", "in_review"] {
            let issue = issue_with_status(status);
            assert!(matches_state(&issue, StateFilter::Open), "{status}");
            assert!(!matches_state(&issue, StateFilter::Closed), "{status}");
        }
        let done = issue_with_status("done");
        assert!(!matches_state(&done, StateFilter::Open));
        assert!(matches_state(&done, StateFilter::Closed));
        assert!(matches_state(&done, StateFilter::All));
    }
}
