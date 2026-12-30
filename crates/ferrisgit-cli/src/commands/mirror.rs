use serde_json::{Value, json};

use crate::cli::MirrorCommand;
use crate::client::Client;
use crate::context::{Context, Repo, short_id, unique_match};
use crate::error::{CliError, Result};
use crate::model::PushMirror;
use crate::output::{clean, confirm, read_stdin};

pub async fn run(context: &Context, command: MirrorCommand) -> Result<()> {
    let (client, repo) = context.repo().await?;
    let route = repo.route("/push-mirrors");
    match command {
        MirrorCommand::List => {
            let mirrors: Vec<PushMirror> = client.get(&route).await?;
            context.out.result(&mirrors, || {
                let rows: Vec<Vec<String>> = mirrors.iter().map(row).collect();
                context.out.table(&rows);
            })
        }
        MirrorCommand::Create {
            url,
            username,
            password_stdin,
            branches,
            tags,
            releases_only,
            force,
            paused,
        } => {
            let password = if password_stdin {
                Some(password_from_stdin()?)
            } else {
                None
            };
            let body = json!({
                "url": url,
                "username": username,
                "password": password,
                "branches": branches,
                "tags": tags,
                "releasesOnly": releases_only,
                "forcePush": force,
                "active": !paused,
            });
            let created: PushMirror = client.post(&route, &body).await?;
            context.out.message(&format!(
                "Created push mirror {} to {}.",
                short_id(&created.id),
                created.url
            ));
            context
                .out
                .result(&created, || context.out.line(&created.id))
        }
        MirrorCommand::Edit {
            id,
            url,
            username,
            password_stdin,
            clear_password,
            branches,
            tags,
            releases_only,
            every_push,
            force,
            no_force,
            pause,
            resume,
        } => {
            let current = find(&client, &repo, &id).await?;
            let password = match (password_stdin, clear_password) {
                (true, _) => Some(password_from_stdin()?),
                (false, true) => Some(String::new()),
                (false, false) => None,
            };
            let mut body = json!({
                "url": url.unwrap_or(current.url),
                "username": username.or(current.username),
                "branches": if branches.is_empty() { current.branches } else { branches },
                "tags": if tags.is_empty() { current.tags } else { tags },
                "releasesOnly": (current.releases_only || releases_only) && !every_push,
                "forcePush": (current.force_push || force) && !no_force,
                "active": (current.active || resume) && !pause,
            });
            if let Some(password) = password {
                body["password"] = Value::String(password);
            }
            let saved: PushMirror = client
                .put(&format!("{route}/{}", current.id), &body)
                .await?;
            context
                .out
                .message(&format!("Saved push mirror {}.", short_id(&saved.id)));
            context.out.result(&saved, || {})
        }
        MirrorCommand::Sync { id } => {
            let mirror = find(&client, &repo, &id).await?;
            let synced: PushMirror = client
                .post(&format!("{route}/{}/sync", mirror.id), &Value::Null)
                .await?;
            context.out.result(&synced, || match &synced.last_error {
                Some(error) => context
                    .out
                    .line(&clean(&format!("Push to {} failed: {error}", synced.url))),
                None => context
                    .out
                    .line(&clean(&format!("Pushed to {}.", synced.url))),
            })?;
            match synced.last_error {
                Some(error) => Err(CliError::Other(format!("the push failed: {error}"))),
                None => Ok(()),
            }
        }
        MirrorCommand::Delete { id } => {
            let mirror = find(&client, &repo, &id).await?;
            confirm(
                context.global.yes,
                &format!("Delete the push mirror to {}?", mirror.url),
            )?;
            client.delete(&format!("{route}/{}", mirror.id)).await?;
            context
                .out
                .message(&format!("Deleted push mirror {}.", short_id(&mirror.id)));
            Ok(())
        }
    }
}

/// Exactly what is on stdin, without a final line break, which is almost never part of a token.
fn password_from_stdin() -> Result<String> {
    let text = read_stdin()?;
    let text = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(&text)
        .to_string();
    if text.is_empty() {
        return Err(CliError::Usage(
            "--password-stdin read nothing: pipe the password or token in".to_string(),
        ));
    }
    Ok(text)
}

/// A mirror by its id, whole or a unique start of it.
async fn find(client: &Client, repo: &Repo, id: &str) -> Result<PushMirror> {
    let mirrors: Vec<PushMirror> = client.get(&repo.route("/push-mirrors")).await?;
    let id = unique_match("push mirror", id, mirrors.iter().map(|m| m.id.as_str()))?;
    mirrors
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| CliError::NotFound(format!("no push mirror {id}")))
}

fn row(mirror: &PushMirror) -> Vec<String> {
    let mut follows: Vec<String> = mirror.branches.clone();
    follows.extend(mirror.tags.iter().map(|t| format!("tag {t}")));
    let mode = if mirror.releases_only {
        "releases only"
    } else {
        "every push"
    };
    let state = match (&mirror.last_error, mirror.active, &mirror.last_success_at) {
        (Some(error), _, _) => format!("error: {error}"),
        (None, false, _) => "paused".to_string(),
        (None, true, Some(at)) => format!("pushed {at}"),
        (None, true, None) => "not run yet".to_string(),
    };
    vec![
        short_id(&mirror.id),
        mirror.url.clone(),
        follows.join(", "),
        mode.to_string(),
        state,
    ]
}
