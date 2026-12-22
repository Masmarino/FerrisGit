use crate::cli::WorkflowCommand;
use crate::context::Context;
use crate::error::Result;
use crate::model::{Workflow, Workflows};

pub async fn run(context: &Context, command: WorkflowCommand) -> Result<()> {
    match command {
        WorkflowCommand::List { git_ref } => {
            let (client, repo) = context.repo().await?;
            let mut route = repo.route("/workflows");
            if let Some(git_ref) = git_ref {
                let encoded: String =
                    url::form_urlencoded::byte_serialize(git_ref.as_bytes()).collect();
                route = format!("{route}?ref={encoded}");
            }
            let listed: Workflows = client.get(&route).await?;
            context.out.result(&listed, || {
                let rows: Vec<Vec<String>> = listed.workflows.iter().map(row).collect();
                context.out.table(&rows);
            })
        }
    }
}

/// Its key (`-` for the pipeline file), what starts it, and its inputs, or why it can't be used.
fn row(workflow: &Workflow) -> Vec<String> {
    let key = workflow.key.clone().unwrap_or_else(|| "-".to_string());
    let name = workflow
        .name
        .clone()
        .unwrap_or_else(|| workflow.path.clone());
    let detail = match &workflow.error {
        Some(error) => format!("invalid: {error}"),
        None => {
            let inputs: Vec<String> = workflow
                .inputs
                .iter()
                .map(|(name, input)| match (&input.default, input.required) {
                    (Some(default), _) => format!("{name}={default}"),
                    (None, true) => format!("{name} (required)"),
                    (None, false) => name.clone(),
                })
                .collect();
            format!(
                "on: {}  inputs: {}",
                workflow.on.join(", "),
                match inputs.is_empty() {
                    true => "-".to_string(),
                    false => inputs.join(", "),
                }
            )
        }
    };
    vec![key, name, detail]
}
