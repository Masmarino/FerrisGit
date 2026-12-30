use serde_json::{Value, json};

use crate::cli::ScheduleCommand;
use crate::client::Client;
use crate::commands::pipeline::{outcome, parse_variables, print_detail, wait_until_finished};
use crate::context::{Context, Repo, short_id, unique_match};
use crate::error::{CliError, Result};
use crate::git::current_branch;
use crate::model::{Pipeline, Schedule};
use crate::output::{clean, confirm};

pub async fn run(context: &Context, command: ScheduleCommand) -> Result<()> {
    let (client, repo) = context.repo().await?;
    let route = repo.route("/pipeline-schedules");
    match command {
        ScheduleCommand::List => {
            let schedules: Vec<Schedule> = client.get(&route).await?;
            context.out.result(&schedules, || {
                let rows: Vec<Vec<String>> = schedules.iter().map(row).collect();
                context.out.table(&rows);
            })
        }
        ScheduleCommand::Create {
            description,
            cron,
            timezone,
            branch,
            workflow,
            variables,
            paused,
        } => {
            let branch = match branch {
                Some(branch) => branch,
                None => current_branch().await.map_err(|_| {
                    CliError::Usage("no current branch: name one with --branch".to_string())
                })?,
            };
            let body = json!({
                "description": description,
                "cron": cron,
                "timezone": timezone,
                "branch": branch,
                "workflow": workflow,
                "variables": parse_variables(&variables)?,
                "active": !paused,
            });
            let created: Schedule = client.post(&route, &body).await?;
            context.out.message(&format!(
                "Created schedule {}{}.",
                short_id(&created.id),
                next_run(&created)
            ));
            context
                .out
                .result(&created, || context.out.line(&created.id))
        }
        ScheduleCommand::Edit {
            id,
            description,
            cron,
            timezone,
            branch,
            workflow,
            main_file,
            variables,
            clear_vars,
            pause,
            resume,
        } => {
            let current = find(&client, &repo, &id).await?;
            let variables = match (variables.is_empty(), clear_vars) {
                (_, true) => Default::default(),
                (true, false) => current.variables.clone(),
                (false, false) => parse_variables(&variables)?,
            };
            let body = json!({
                "description": description.unwrap_or(current.description),
                "cron": cron.unwrap_or(current.cron),
                "timezone": timezone.unwrap_or(current.timezone),
                "branch": branch.unwrap_or(current.branch),
                "workflow": if main_file { None } else { workflow.or(current.workflow) },
                "variables": variables,
                "active": (current.active || resume) && !pause,
            });
            let saved: Schedule = client
                .put(&format!("{route}/{}", current.id), &body)
                .await?;
            context.out.message(&format!(
                "Saved schedule {}{}.",
                short_id(&saved.id),
                next_run(&saved)
            ));
            context.out.result(&saved, || {})
        }
        ScheduleCommand::Run { id, watch } => {
            let schedule = find(&client, &repo, &id).await?;
            let started: Pipeline = client
                .post(&format!("{route}/{}/run", schedule.id), &Value::Null)
                .await?;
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
        ScheduleCommand::Delete { id } => {
            let schedule = find(&client, &repo, &id).await?;
            confirm(
                context.global.yes,
                &format!("Delete the schedule \"{}\"?", clean(&schedule.description)),
            )?;
            client.delete(&format!("{route}/{}", schedule.id)).await?;
            context
                .out
                .message(&format!("Deleted schedule {}.", short_id(&schedule.id)));
            Ok(())
        }
    }
}

/// A schedule by its id, whole or a unique start of it.
async fn find(client: &Client, repo: &Repo, id: &str) -> Result<Schedule> {
    let schedules: Vec<Schedule> = client.get(&repo.route("/pipeline-schedules")).await?;
    let id = unique_match("schedule", id, schedules.iter().map(|s| s.id.as_str()))?;
    schedules
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| CliError::NotFound(format!("no schedule {id}")))
}

fn next_run(schedule: &Schedule) -> String {
    match &schedule.next_run_at {
        Some(at) => format!(", next run at {at}"),
        None => ", paused".to_string(),
    }
}

fn row(schedule: &Schedule) -> Vec<String> {
    let state = match (&schedule.last_error, schedule.active) {
        (Some(error), _) => format!("error: {error}"),
        (None, false) => "paused".to_string(),
        (None, true) => schedule
            .last_pipeline
            .as_ref()
            .map(|p| p.status.clone())
            .unwrap_or_default(),
    };
    vec![
        short_id(&schedule.id),
        schedule.description.clone(),
        format!("{} ({})", schedule.cron, schedule.timezone),
        match &schedule.workflow {
            Some(workflow) => format!("{} ({workflow})", schedule.branch),
            None => schedule.branch.clone(),
        },
        schedule.next_run_at.clone().unwrap_or_default(),
        state,
    ]
}
