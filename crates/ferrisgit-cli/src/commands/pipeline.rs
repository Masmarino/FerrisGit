use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use crate::cli::PipelineCommand;
use crate::client::{Client, TRANSFER_TIMEOUT};
use crate::commands::mr;
use crate::context::{Context, is_full_id, short_id, unique_match};
use crate::error::{CliError, Result};
use crate::git::current_branch;
use crate::model::{Job, MergeRequest, Pipeline, PipelineDetail, is_finished};
use crate::output::{clean, confirm};

/// What the web interface polls at. Each poll carries all the logs, so more often wouldn't be kind to the server.
const POLL_INTERVAL: Duration = Duration::from_secs(3);

pub async fn run(context: &Context, command: PipelineCommand) -> Result<()> {
    match command {
        PipelineCommand::List { limit } => {
            let (client, repo) = context.repo().await?;
            let mut pipelines: Vec<Pipeline> = client.get(&repo.route("/pipelines")).await?;
            pipelines.truncate(limit);
            context.out.result(&pipelines, || {
                let rows: Vec<Vec<String>> = pipelines
                    .iter()
                    .map(|p| {
                        vec![
                            short_id(&p.id),
                            p.status.clone(),
                            p.commit_sha.chars().take(8).collect(),
                            p.created_at.clone(),
                            p.commit_message
                                .as_deref()
                                .and_then(|m| m.lines().next())
                                .unwrap_or("")
                                .to_string(),
                        ]
                    })
                    .collect();
                context.out.table(&rows);
            })
        }
        PipelineCommand::View { id, mr, watch } => {
            let (client, id) = resolve(context, id.as_deref(), mr.as_deref()).await?;
            let detail = if watch {
                wait_until_finished(context, &client, &id).await?
            } else {
                get(&client, &id).await?
            };
            context
                .out
                .result(&detail, || print_detail(context, &detail))?;
            if watch { outcome(&detail) } else { Ok(()) }
        }
        PipelineCommand::Logs {
            id,
            mr,
            job,
            follow,
        } => {
            let (client, id) = resolve(context, id.as_deref(), mr.as_deref()).await?;
            logs(context, &client, &id, job.as_deref(), follow).await
        }
        PipelineCommand::Rerun { id, mr, job } => {
            let (client, id) = resolve(context, id.as_deref(), mr.as_deref()).await?;
            let route = match job {
                Some(name) => {
                    let detail = get(&client, &id).await?;
                    let job = detail.jobs.iter().find(|j| j.name == name).ok_or_else(|| {
                        CliError::NotFound(format!(
                            "no job named {name} in pipeline {}",
                            short_id(&id)
                        ))
                    })?;
                    format!("/pipelines/{id}/jobs/{}/rerun", job.id)
                }
                None => format!("/pipelines/{id}/rerun"),
            };
            let started: Pipeline = client.post(&route, &serde_json::json!({})).await?;
            context.out.message(&format!(
                "Running pipeline {} again as {}.",
                short_id(&id),
                short_id(&started.id)
            ));
            context
                .out
                .result(&started, || context.out.line(&started.id))
        }
        PipelineCommand::Run {
            workflow,
            git_ref,
            branch,
            tag,
            variables,
            watch,
        } => {
            let variables = parse_variables(&variables)?;
            let mut target = match (git_ref, branch, tag) {
                (Some(git_ref), _, _) => serde_json::json!({ "ref": git_ref }),
                (None, _, Some(tag)) => serde_json::json!({ "tag": tag }),
                (None, Some(branch), None) => serde_json::json!({ "branch": branch }),
                (None, None, None) => {
                    let branch = current_branch().await.map_err(|_| {
                        CliError::Usage(
                            "no current branch: name one with --ref, --branch or --tag".to_string(),
                        )
                    })?;
                    serde_json::json!({ "branch": branch })
                }
            };
            target["variables"] = serde_json::json!(variables);
            if let Some(workflow) = workflow {
                target["workflow"] = serde_json::json!(workflow);
            }
            let (client, repo) = context.repo().await?;
            let started: Pipeline = client.post(&repo.route("/pipelines"), &target).await?;
            context
                .out
                .message(&format!("Started pipeline {}.", short_id(&started.id)));
            if watch {
                let detail = wait_until_finished(context, &client, &started.id).await?;
                context
                    .out
                    .result(&detail, || print_detail(context, &detail))?;
                return outcome(&detail);
            }
            context
                .out
                .result(&started, || context.out.line(&started.id))
        }
        PipelineCommand::Play { id, mr, job } => {
            let (client, id) = resolve(context, id.as_deref(), mr.as_deref()).await?;
            let detail = get(&client, &id).await?;
            let found = detail.jobs.iter().find(|j| j.name == job).ok_or_else(|| {
                CliError::NotFound(format!("no job named {job} in pipeline {}", short_id(&id)))
            })?;
            let started: Job = client
                .post(
                    &format!("/pipelines/{id}/jobs/{}/play", found.id),
                    &serde_json::json!({}),
                )
                .await?;
            context.out.message(&format!(
                "Started job {} of pipeline {}.",
                clean(&started.name),
                short_id(&id)
            ));
            context
                .out
                .result(&started, || context.out.line(&started.id))
        }
        PipelineCommand::Artifacts {
            id,
            mr,
            job,
            output,
            clobber,
        } => {
            let (client, id) = resolve(context, id.as_deref(), mr.as_deref()).await?;
            let detail = get(&client, &id).await?;
            let found = detail.jobs.iter().find(|j| j.name == job).ok_or_else(|| {
                CliError::NotFound(format!("no job named {job} in pipeline {}", short_id(&id)))
            })?;
            if found.artifacts.is_none() {
                return Err(CliError::NotFound(format!(
                    "job {job} of pipeline {} has no artifacts, or they expired",
                    short_id(&id)
                )));
            }
            let route = format!("/pipelines/{id}/jobs/{}/artifacts", found.id);
            let saved = download_artifacts(&client, &route, &job, output, clobber).await?;
            if let Some(path) = &saved {
                context.out.message(&format!("Saved {}.", path.display()));
            }
            let saved = saved.map(|path| path.display().to_string());
            context.out.result(&saved, || {})
        }
        PipelineCommand::Cancel { id } => {
            let (client, id) = resolve(context, Some(&id), None).await?;
            confirm(
                context.global.yes,
                &format!("Cancel pipeline {}?", short_id(&id)),
            )?;
            client
                .post_empty(&format!("/pipelines/{id}/cancel"))
                .await?;
            context
                .out
                .message(&format!("Cancelled pipeline {}.", short_id(&id)));
            let detail = get(&client, &id).await?;
            context.out.result(&detail.pipeline, || {})
        }
    }
}

/// Saves the archive at `output`, or `<job>-artifacts.tar.gz`, or writes it out for `-`. Returns where it went.
async fn download_artifacts(
    client: &Client,
    route: &str,
    job: &str,
    output: Option<std::path::PathBuf>,
    clobber: bool,
) -> Result<Option<std::path::PathBuf>> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    let to_stdout = output.as_deref() == Some(std::path::Path::new("-"));
    let path = output.unwrap_or_else(|| {
        let name: String = job
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        std::path::PathBuf::from(format!(
            "{}-artifacts.tar.gz",
            name.trim_matches(['.', '-'])
        ))
    });
    if !to_stdout && path.exists() && !clobber {
        return Err(CliError::Usage(format!(
            "{} already exists: pass --clobber to replace it",
            path.display()
        )));
    }
    let request = client
        .request(reqwest::Method::GET, route)
        .timeout(TRANSFER_TIMEOUT);
    let response = client.send(request).await?;
    let mut stream = response.bytes_stream();
    if to_stdout {
        let mut out = tokio::io::stdout();
        while let Some(chunk) = stream.next().await {
            let chunk =
                chunk.map_err(|e| CliError::Server(format!("the download stopped: {e}")))?;
            out.write_all(&chunk)
                .await
                .map_err(|e| CliError::Other(format!("could not write: {e}")))?;
        }
        out.flush()
            .await
            .map_err(|e| CliError::Other(format!("could not write: {e}")))?;
        return Ok(None);
    }
    let failed =
        |e: std::io::Error| CliError::Other(format!("could not write {}: {e}", path.display()));
    // Beside the target, so that an interrupted transfer never leaves a truncated file under the real name.
    let partial = path.with_extension("fgit-partial");
    let mut file = tokio::fs::File::create(&partial).await.map_err(failed)?;
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(e) => {
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(CliError::Server(format!("the download stopped: {e}")));
            }
        };
        file.write_all(&chunk).await.map_err(failed)?;
    }
    file.flush().await.map_err(failed)?;
    drop(file);
    tokio::fs::rename(&partial, &path).await.map_err(failed)?;
    Ok(Some(path))
}

/// `KEY=VALUE`, each once. The server checks the names.
pub(crate) fn parse_variables(pairs: &[String]) -> Result<BTreeMap<String, String>> {
    let mut variables = BTreeMap::new();
    for pair in pairs {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| CliError::Usage(format!("--var {pair}: expected KEY=VALUE")))?;
        if variables
            .insert(key.to_string(), value.to_string())
            .is_some()
        {
            return Err(CliError::Usage(format!("--var {key} is given twice")));
        }
    }
    Ok(variables)
}

async fn get(client: &Client, id: &str) -> Result<PipelineDetail> {
    client.get(&format!("/pipelines/{id}")).await
}

/// From a merge request, an id (whole or a unique start), or the newest pipeline of the repository.
async fn resolve(
    context: &Context,
    id: Option<&str>,
    merge_request: Option<&str>,
) -> Result<(Client, String)> {
    if let Some(reference) = merge_request {
        let (client, mr_id) = mr::resolve_id(context, Some(reference)).await?;
        let found: MergeRequest = client.get(&format!("/merge-requests/{mr_id}")).await?;
        let pipeline = found.pipeline.ok_or_else(|| {
            CliError::NotFound(format!(
                "merge request {} has no pipeline",
                short_id(&mr_id)
            ))
        })?;
        return Ok((client, pipeline.id));
    }
    if let Some(id) = id
        && is_full_id(id)
    {
        return Ok((context.client(None).await?, id.to_lowercase()));
    }
    let (client, repo) = context.repo().await?;
    let pipelines: Vec<Pipeline> = client.get(&repo.route("/pipelines")).await?;
    let id = match id {
        Some(prefix) => unique_match("pipeline", prefix, pipelines.iter().map(|p| p.id.as_str()))?,
        None => pipelines
            .first()
            .map(|p| p.id.clone())
            .ok_or_else(|| CliError::NotFound("this repository has no pipeline".to_string()))?,
    };
    Ok((client, id))
}

pub(crate) async fn wait_until_finished(
    context: &Context,
    client: &Client,
    id: &str,
) -> Result<PipelineDetail> {
    let mut last_status = String::new();
    loop {
        let detail = get(client, id).await?;
        if detail.pipeline.status != last_status {
            context.out.message(&format!(
                "pipeline {}: {}",
                short_id(id),
                detail.pipeline.status
            ));
            last_status.clone_from(&detail.pipeline.status);
        }
        if is_finished(&detail.pipeline.status) {
            return Ok(detail);
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// The result was printed: what's left is telling the script whether it can go on.
pub(crate) fn outcome(detail: &PipelineDetail) -> Result<()> {
    if detail.pipeline.status == "success" {
        return Ok(());
    }
    let why = detail
        .pipeline
        .error
        .as_deref()
        .map_or(String::new(), |error| format!(": {}", clean(error)));
    Err(CliError::Other(format!(
        "pipeline {} ended as {}{why}",
        short_id(&detail.pipeline.id),
        detail.pipeline.status
    )))
}

/// What's new in a log since last time. Logs only grow, except when retention empties one, which starts it over. Byte offsets
/// can fall inside a character only if the log changed under us, and then nothing printable is lost by waiting.
fn new_part<'a>(log: &'a str, seen: &mut usize) -> &'a str {
    if log.len() < *seen {
        *seen = 0;
    }
    match log.get(*seen..) {
        Some(part) => {
            *seen = log.len();
            part
        }
        None => "",
    }
}

async fn logs(
    context: &Context,
    client: &Client,
    id: &str,
    job: Option<&str>,
    follow: bool,
) -> Result<()> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    loop {
        let detail = get(client, id).await?;
        let selected: Vec<_> = detail
            .jobs
            .iter()
            .filter(|j| job.is_none_or(|wanted| j.name == wanted))
            .collect();
        if let Some(job) = job
            && selected.is_empty()
        {
            let finished = is_finished(&detail.pipeline.status);
            if finished || !follow {
                return Err(CliError::NotFound(format!(
                    "no job named {job} in pipeline {}",
                    short_id(id)
                )));
            }
        }

        if context.out.wants_json() {
            // There's no stream to speak of in JSON: the logs of the finished state, once.
            if !follow || is_finished(&detail.pipeline.status) {
                let jobs: Vec<_> = selected
                    .iter()
                    .map(|j| serde_json::json!({ "name": j.name, "status": j.status, "logs": j.logs }))
                    .collect();
                context.out.print_json(&serde_json::Value::Array(jobs))?;
                return if follow { outcome(&detail) } else { Ok(()) };
            }
        } else {
            let several = selected.len() > 1;
            for job in &selected {
                let offset = seen.entry(job.id.clone()).or_insert(0);
                let part = new_part(&job.logs, offset);
                if part.is_empty() {
                    continue;
                }
                let text = context.out.terminal_text(part);
                if several {
                    for line in text.lines() {
                        context.out.line(&format!("[{}] {line}", clean(&job.name)));
                    }
                } else {
                    context.out.raw(&text);
                }
            }
            if !follow {
                return Ok(());
            }
            if is_finished(&detail.pipeline.status) {
                return outcome(&detail);
            }
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

pub(crate) fn print_detail(context: &Context, detail: &PipelineDetail) {
    let pipeline = &detail.pipeline;
    let mut rows = vec![
        vec!["id".to_string(), pipeline.id.clone()],
        vec!["status".to_string(), pipeline.status.clone()],
        vec!["commit".to_string(), pipeline.commit_sha.clone()],
        vec!["created".to_string(), pipeline.created_at.clone()],
    ];
    if let Some(workflow) = &pipeline.workflow {
        let name = workflow.name.as_deref().unwrap_or(&workflow.key);
        rows.insert(1, vec!["workflow".to_string(), name.to_string()]);
    }
    context.out.table(&rows);
    if let Some(error) = &pipeline.error {
        context.out.line(&format!("error: {}", clean(error)));
    }
    if !detail.jobs.is_empty() {
        context.out.line("");
        let rows: Vec<Vec<String>> = detail
            .jobs
            .iter()
            .map(|job| {
                let by = job
                    .started_by
                    .as_ref()
                    .map_or(String::new(), |user| format!("by {}", user.username));
                vec![job.stage.clone(), job.name.clone(), job.status.clone(), by]
            })
            .collect();
        context.out.table(&rows);
    }
    if !detail.variables.is_empty() {
        context.out.line("");
        let rows: Vec<Vec<String>> = detail
            .variables
            .iter()
            .map(|(key, value)| vec![key.clone(), value.clone()])
            .collect();
        context.out.table(&rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_are_key_equals_value_each_once() {
        let parsed =
            parse_variables(&["A=1".to_string(), "B=x=y".to_string(), "C=".to_string()]).unwrap();
        assert_eq!(parsed["B"], "x=y");
        assert_eq!(parsed["C"], "");
        assert!(parse_variables(&["A".to_string()]).is_err());
        assert!(parse_variables(&["A=1".to_string(), "A=2".to_string()]).is_err());
    }

    #[test]
    fn only_what_is_new_in_a_log_prints() {
        let mut seen = 0;
        assert_eq!(new_part("one\n", &mut seen), "one\n");
        assert_eq!(new_part("one\n", &mut seen), "");
        assert_eq!(new_part("one\ntwo\n", &mut seen), "two\n");
    }

    #[test]
    fn a_log_emptied_by_retention_starts_over() {
        let mut seen = 8;
        assert_eq!(new_part("", &mut seen), "");
        assert_eq!(new_part("again\n", &mut seen), "again\n");
    }

    #[test]
    fn an_offset_inside_a_character_waits_instead_of_panicking() {
        let mut seen = 1;
        assert_eq!(new_part("é", &mut seen), "");
        assert_eq!(seen, 1);
    }
}
