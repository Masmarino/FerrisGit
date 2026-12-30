//! Several pipeline files per repository: the main one, and every workflow under `.ferrisgit/workflows/`. Each says
//! what starts it (`on`), may take typed `inputs` when started by hand, and may call another workflow as one of its jobs.

use schemars::JsonSchema;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::pipeline_definition::{JobDefinition, MAX_JOBS, PipelineDefinition, weight_of};
use crate::settings::is_env_name;

/// Where the workflows of a repository live, next to its main pipeline file.
pub const WORKFLOWS_DIR: &str = ".ferrisgit/workflows";
/// More workflow files than that are not read: a push would start too many pipelines.
pub const MAX_WORKFLOWS: usize = 20;
/// Inputs a workflow may declare.
pub const MAX_INPUTS: usize = 20;
const MAX_KEY_CHARS: usize = 64;

/// What starts the pipelines of a pipeline file.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// A branch moved: a push, or a merge.
    Push,
    /// A tag was pushed, or created by a release.
    Tag,
    MergeRequest,
    Schedule,
    /// Someone starts it: "Run pipeline", the API or `fgit pipeline run`.
    Manual,
}

impl Trigger {
    pub const ALL: [Trigger; 5] = [
        Trigger::Push,
        Trigger::Tag,
        Trigger::MergeRequest,
        Trigger::Schedule,
        Trigger::Manual,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Push => "push",
            Self::Tag => "tag",
            Self::MergeRequest => "merge_request",
            Self::Schedule => "schedule",
            Self::Manual => "manual",
        }
    }
}

/// The type of an input.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InputType {
    #[default]
    String,
    Boolean,
    Choice,
}

/// An input of a workflow, given when someone starts it or when another workflow calls it. Its value reaches the jobs as
/// a variable of the same name.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputDefinition {
    #[serde(default, rename = "type")]
    pub kind: InputType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// A YAML scalar: `false` for a boolean, a text otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<serde_json::Value>")]
    pub default: Option<serde_yaml_ng::Value>,
    /// The values a `choice` takes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

impl InputDefinition {
    /// The default as the text a job receives, when there is one and it is a scalar.
    pub fn default_text(&self) -> Option<String> {
        scalar_text(self.default.as_ref()?)
    }

    fn check(&self, name: &str) -> Result<(), String> {
        if let Some(problem) = variable_name_problem(name) {
            return Err(format!("input '{name}': {problem}"));
        }
        if self.default.is_some() && self.default_text().is_none() {
            return Err(format!(
                "input '{name}': `default` is a text, a number or a boolean"
            ));
        }
        if self.required && self.default.is_some() {
            return Err(format!(
                "input '{name}' is required and has a `default`: keep one of the two"
            ));
        }
        match self.kind {
            InputType::String => {
                if !self.options.is_empty() {
                    return Err(format!("input '{name}': only a `choice` has `options`"));
                }
            }
            InputType::Boolean => {
                if !self.options.is_empty() {
                    return Err(format!("input '{name}': only a `choice` has `options`"));
                }
                if let Some(default) = self.default_text()
                    && default != "true"
                    && default != "false"
                {
                    return Err(format!(
                        "input '{name}': the `default` of a boolean is true or false"
                    ));
                }
            }
            InputType::Choice => {
                if self.options.is_empty() {
                    return Err(format!("input '{name}': a `choice` lists its `options`"));
                }
                if let Some(default) = self.default_text()
                    && !self.options.contains(&default)
                {
                    return Err(format!(
                        "input '{name}': the `default` '{default}' is not one of its `options`"
                    ));
                }
            }
        }
        Ok(())
    }

    fn accept(&self, name: &str, value: &str) -> Result<(), String> {
        match self.kind {
            InputType::String => Ok(()),
            InputType::Boolean if value == "true" || value == "false" => Ok(()),
            InputType::Boolean => Err(format!("input '{name}' is true or false, not '{value}'")),
            InputType::Choice if self.options.iter().any(|option| option == value) => Ok(()),
            InputType::Choice => Err(format!(
                "input '{name}' is one of {}, not '{value}'",
                self.options.join(", ")
            )),
        }
    }
}

fn scalar_text(value: &serde_yaml_ng::Value) -> Option<String> {
    match value {
        serde_yaml_ng::Value::String(text) => Some(text.clone()),
        serde_yaml_ng::Value::Bool(flag) => Some(flag.to_string()),
        serde_yaml_ng::Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// What is wrong with a name given to jobs as a variable, or `None`.
pub fn variable_name_problem(name: &str) -> Option<&'static str> {
    if !is_env_name(name) {
        return Some("a name is letters, digits and _, not starting with a digit");
    }
    if name.starts_with("CI_") || name.starts_with("FERRISGIT_") {
        return Some("names starting with CI_ or FERRISGIT_ are set by FerrisGit");
    }
    None
}

/// Whether `key` can name a workflow: what its file is called, without `.yml`. Lowercase letters, digits, `-` and `_`,
/// starting with a letter or a digit.
pub fn is_workflow_key(key: &str) -> bool {
    key.len() <= MAX_KEY_CHARS
        && key
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// The workflow a file of `WORKFLOWS_DIR` holds, from its name: `release.yml` is `release`. `None` for a file that isn't
/// a workflow, which is not read.
pub fn workflow_key_of_file(file_name: &str) -> Option<&str> {
    let key = file_name
        .strip_suffix(".yml")
        .or_else(|| file_name.strip_suffix(".yaml"))?;
    is_workflow_key(key).then_some(key)
}

/// Where a workflow's file is, for each extension it may have.
pub fn workflow_paths(key: &str) -> [String; 2] {
    [
        format!("{WORKFLOWS_DIR}/{key}.yml"),
        format!("{WORKFLOWS_DIR}/{key}.yaml"),
    ]
}

impl PipelineDefinition {
    /// What starts it: `on`, or everything when the file doesn't say.
    pub fn triggers(&self) -> Vec<Trigger> {
        match &self.on {
            Some(on) => Trigger::ALL
                .into_iter()
                .filter(|t| on.contains(t))
                .collect(),
            None => Trigger::ALL.to_vec(),
        }
    }

    pub fn starts_on(&self, trigger: Trigger) -> bool {
        self.on.as_ref().is_none_or(|on| on.contains(&trigger))
    }

    /// Whether one of its jobs calls a workflow.
    pub fn calls_workflows(&self) -> bool {
        self.jobs.values().any(|job| job.workflow.is_some())
    }

    /// What is wrong with `name`, `on` and `inputs`, as a sentence.
    pub(crate) fn check_workflow_keys(&self) -> Option<String> {
        if self
            .name
            .as_deref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Some("`name` is empty".to_string());
        }
        if self
            .name
            .as_deref()
            .is_some_and(|name| name.chars().count() > 100)
        {
            return Some("`name` is at most 100 characters".to_string());
        }
        if self.on.as_ref().is_some_and(Vec::is_empty) {
            return Some("`on` lists nothing, so nothing would start it: list at least one of push, tag, merge_request, schedule, manual".to_string());
        }
        if self.inputs.len() > MAX_INPUTS {
            return Some(format!("a workflow has at most {MAX_INPUTS} inputs"));
        }
        self.inputs
            .iter()
            .find_map(|(name, input)| input.check(name).err())
    }

    /// What the inputs are when nobody gives them, as on a push: their defaults. One without a default is left out.
    pub fn input_defaults(&self) -> BTreeMap<String, String> {
        self.inputs
            .iter()
            .filter_map(|(name, input)| Some((name.clone(), input.default_text()?)))
            .collect()
    }

    /// The values of the inputs, from those `given`: each must be declared and of its type, and a required one must be
    /// there. Those left out take their default; an optional one without default is left out too. A file that declares
    /// no input takes any variable whose name a job may receive.
    pub fn resolve_inputs(
        &self,
        given: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, String> {
        if self.inputs.is_empty() {
            return Ok(given.clone());
        }
        if let Some(unknown) = given.keys().find(|key| !self.inputs.contains_key(*key)) {
            let declared: Vec<&str> = self.inputs.keys().map(String::as_str).collect();
            return Err(format!(
                "'{unknown}' is not an input of this workflow, which takes {}",
                declared.join(", ")
            ));
        }
        let mut values = BTreeMap::new();
        for (name, input) in &self.inputs {
            match given.get(name) {
                Some(value) => {
                    input.accept(name, value)?;
                    values.insert(name.clone(), value.clone());
                }
                None if input.required => {
                    return Err(format!("input '{name}' is required"));
                }
                None => {
                    if let Some(default) = input.default_text() {
                        values.insert(name.clone(), default);
                    }
                }
            }
        }
        Ok(values)
    }
}

/// What is wrong with a job that calls a workflow, as the end of a sentence about it.
pub(crate) fn check_call(job: &JobDefinition) -> Option<String> {
    let workflow = job.workflow.as_deref()?;
    if !is_workflow_key(workflow) {
        return Some(format!(
            "'{workflow}' can't name a workflow: lowercase letters, digits, - and _, as its file under {WORKFLOWS_DIR}"
        ));
    }
    if !job.variables.is_empty() || !job.tags.is_empty() || !job.cache.is_empty() {
        return Some(
            "it calls a workflow, so it has no `variables`, `tags` or `cache`: give the workflow its inputs with `with`"
                .to_string(),
        );
    }
    if job
        .rules
        .as_ref()
        .is_some_and(|rules| rules.manual == Some(true))
    {
        return Some(
            "it calls a workflow and can't wait to be started: mark `manual` the jobs of that workflow".to_string(),
        );
    }
    if let Some((key, problem)) = job
        .with
        .keys()
        .find_map(|key| variable_name_problem(key).map(|problem| (key, problem)))
    {
        return Some(format!("`with` '{key}': {problem}"));
    }
    if let Some(secret) = job.secrets.iter().find(|secret| !is_env_name(secret)) {
        return Some(format!("`secrets` '{secret}' can't name a variable"));
    }
    None
}

/// A job a call brings into the pipeline of its caller, or one of the caller's own.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedJobDefinition {
    pub name: String,
    pub job: JobDefinition,
    /// For a job of a called workflow, the only CI variables of the repository it receives. `None` gives it those of any
    /// job of its pipeline.
    pub secrets: Option<Vec<String>>,
}

/// A workflow called by a job of the pipeline being made, read at its commit.
pub struct CalledWorkflow<'a> {
    pub definition: &'a PipelineDefinition,
    /// Its jobs that its `rules` keep for this pipeline.
    pub jobs: BTreeMap<&'a str, &'a JobDefinition>,
    /// Its inputs, from the call's `with`.
    pub inputs: BTreeMap<String, String>,
}

/// The distinct workflows the jobs of one file call.
pub const MAX_CALLED_WORKFLOWS: usize = 20;
/// What the jobs of a pipeline take together, scripts and variables included, once each call is replaced by the jobs it
/// brings.
pub const MAX_PIPELINE_BYTES: usize = 8 * 1024 * 1024;

/// Why `expand_calls` must not be asked for this pipeline, if so. A few bytes of a call count once per job it brings, so
/// this adds up what the result would take before any of it is built. `called` has each call with its workflow and the
/// inputs it gives.
pub fn calls_problem<'a>(
    caller: &PipelineDefinition,
    called: impl Iterator<
        Item = (
            &'a str,
            &'a PipelineDefinition,
            &'a BTreeMap<String, String>,
        ),
    >,
) -> Option<String> {
    let mut jobs = caller.jobs.len();
    let mut bytes: usize = caller.jobs.values().map(JobDefinition::weight).sum();
    let mut brought: BTreeMap<&str, usize> = BTreeMap::new();
    for (name, workflow, inputs) in called {
        let count = workflow.jobs.len();
        let secrets = caller.jobs.get(name).map_or(&[][..], |job| &job.secrets);
        let given = weight_of(
            inputs
                .iter()
                .flat_map(|(key, value)| [key, value])
                .chain(secrets),
        );
        let own: usize = workflow.jobs.values().map(JobDefinition::weight).sum();
        jobs = jobs + count - 1;
        bytes = bytes
            .saturating_add(own)
            .saturating_add(given.saturating_mul(count));
        brought.insert(name, count);
    }
    if jobs > MAX_JOBS {
        return Some(format!(
            "the pipeline has {jobs} jobs with those of the workflows it calls, and {MAX_JOBS} is the most it can have"
        ));
    }
    // What needs a call needs each job it brings, and each job of a call needs what the call needs.
    let expanded: usize = caller
        .jobs
        .iter()
        .map(|(name, job)| {
            let needs: BTreeSet<&str> = job.needs.iter().map(String::as_str).collect();
            let each: usize = needs
                .iter()
                .filter_map(|need| {
                    let count = brought.get(need)?;
                    Some(count * (need.len() + size_of::<String>()))
                })
                .sum();
            let own = weight_of(&job.needs);
            (each + own) * brought.get(name.as_str()).copied().unwrap_or(1)
        })
        .fold(0, usize::saturating_add);
    (bytes.saturating_add(expanded) > MAX_PIPELINE_BYTES).then(|| {
        format!(
            "the scripts, variables and `needs` of the pipeline take more than {} MiB with those of the workflows it calls",
            MAX_PIPELINE_BYTES / (1024 * 1024)
        )
    })
}

/// The jobs of a pipeline once each call is replaced by the jobs of the workflow it calls, in stage order. A called
/// job is named `<call>/<job>` and runs in the stage of the call: its own stages become `needs`, on the jobs of its
/// earlier stages, and the first ones need what the call needs. A job that needs the call needs every job it brings.
/// A call that brings no job is left out, and so is whatever needs it, as `rules` do.
pub fn expand_calls(
    caller: &PipelineDefinition,
    selected: &BTreeMap<&str, &JobDefinition>,
    called: &BTreeMap<String, CalledWorkflow<'_>>,
) -> Vec<PlannedJobDefinition> {
    let stage_rank = |stages: &[String], stage: &str| {
        stages.iter().position(|s| s == stage).unwrap_or(usize::MAX)
    };
    // What each call is replaced with, in its workflow's stage order.
    let mut brought: BTreeMap<&str, Vec<(&str, &JobDefinition)>> = BTreeMap::new();
    for (name, job) in selected {
        if job.workflow.is_none() {
            continue;
        }
        let mut jobs: Vec<(&str, &JobDefinition)> = called
            .get(*name)
            .map(|workflow| workflow.jobs.iter().map(|(n, j)| (*n, *j)).collect())
            .unwrap_or_default();
        if let Some(workflow) = called.get(*name) {
            jobs.sort_by_key(|(inner, job)| {
                (stage_rank(&workflow.definition.stages, &job.stage), *inner)
            });
        }
        brought.insert(name, jobs);
    }
    let expand_need = |need: &str| -> Vec<String> {
        match brought.get(need) {
            // A call that brought nothing stays named, and as nothing has that name, what needs it is left out below.
            Some(jobs) if !jobs.is_empty() => jobs
                .iter()
                .map(|(inner, _)| format!("{need}/{inner}"))
                .collect(),
            _ => vec![need.to_string()],
        }
    };

    let mut planned: Vec<PlannedJobDefinition> = Vec::new();
    for (name, job) in selected {
        let mut seen = BTreeSet::new();
        let needs: Vec<String> = job
            .needs
            .iter()
            .filter(|need| seen.insert(need.as_str()))
            .flat_map(|need| expand_need(need))
            .collect();
        let Some(jobs) = brought.get(*name) else {
            planned.push(PlannedJobDefinition {
                name: name.to_string(),
                job: JobDefinition {
                    needs,
                    ..(*job).clone()
                },
                secrets: None,
            });
            continue;
        };
        let Some(workflow) = called.get(*name) else {
            continue;
        };
        for (inner, inner_job) in jobs {
            let rank = stage_rank(&workflow.definition.stages, &inner_job.stage);
            let mut inner_needs: Vec<String> = if inner_job.needs.is_empty() {
                jobs.iter()
                    .filter(|(_, other)| {
                        stage_rank(&workflow.definition.stages, &other.stage) < rank
                    })
                    .map(|(other, _)| format!("{name}/{other}"))
                    .collect()
            } else {
                inner_job
                    .needs
                    .iter()
                    .map(|need| format!("{name}/{need}"))
                    .collect()
            };
            if inner_needs.is_empty() {
                inner_needs = needs.clone();
            }
            let mut variables = inner_job.variables.clone();
            variables.extend(workflow.inputs.clone());
            planned.push(PlannedJobDefinition {
                name: format!("{name}/{inner}"),
                job: JobDefinition {
                    stage: job.stage.clone(),
                    needs: inner_needs,
                    variables,
                    ..(*inner_job).clone()
                },
                secrets: Some(job.secrets.clone()),
            });
        }
    }

    // A need that names nothing left, a call that brought no job, leaves its job out, and so on.
    loop {
        let names: BTreeSet<String> = planned.iter().map(|p| p.name.clone()).collect();
        let before = planned.len();
        planned.retain(|p| p.job.needs.iter().all(|need| names.contains(need)));
        if planned.len() == before {
            break;
        }
    }
    // Within a stage, a called workflow keeps its own order, which the job list shows.
    let order: BTreeMap<String, usize> = brought
        .iter()
        .flat_map(|(call, jobs)| {
            jobs.iter()
                .enumerate()
                .map(move |(index, (inner, _))| (format!("{call}/{inner}"), index))
        })
        .collect();
    planned.sort_by(|a, b| {
        let key = |p: &PlannedJobDefinition| {
            let call = p
                .name
                .split_once('/')
                .map(|(call, _)| call)
                .unwrap_or(&p.name);
            (
                stage_rank(&caller.stages, &p.job.stage),
                call.to_string(),
                order.get(&p.name).copied().unwrap_or(0),
            )
        };
        key(a).cmp(&key(b))
    });
    planned
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline_definition::{
        PipelineDefinitionError, parse_pipeline_definition, render_pipeline_definition,
    };
    use crate::pipeline_rules::{RuleEvent, select_jobs};

    const RELEASE: &str = r#"
name: Release
on: [manual]
inputs:
  version:
    type: string
    description: The version to publish
    required: true
  dry_run:
    type: boolean
    default: false
  target:
    type: choice
    options: [staging, production]
    default: staging
stages: [test, build]
jobs:
  tests:
    stage: test
    workflow: tests
    with: { SUITE: full }
    secrets: [CODECOV_TOKEN]
  build:
    stage: build
    image: alpine:3
    script: ["./build.sh"]
    needs: [tests]
"#;

    const TESTS: &str = r#"
stages: [lint, test]
jobs:
  clippy:
    stage: lint
    image: rust:1
    script: [cargo clippy]
  unit:
    stage: test
    image: rust:1
    script: [cargo test]
  docs:
    stage: test
    image: rust:1
    script: [cargo doc]
    rules: { branches: [main] }
"#;

    fn given(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn reads_the_name_the_triggers_the_inputs_and_a_call() {
        let release = parse_pipeline_definition(RELEASE).unwrap();

        assert_eq!(release.name.as_deref(), Some("Release"));
        assert_eq!(release.triggers(), vec![Trigger::Manual]);
        assert!(!release.starts_on(Trigger::Push));
        assert_eq!(release.inputs["dry_run"].kind, InputType::Boolean);
        assert_eq!(
            release.inputs["dry_run"].default_text().as_deref(),
            Some("false")
        );
        let call = &release.jobs["tests"];
        assert_eq!(call.workflow.as_deref(), Some("tests"));
        assert_eq!(call.with, given(&[("SUITE", "full")]));
        assert_eq!(call.secrets, vec!["CODECOV_TOKEN".to_string()]);
        assert!(call.image.is_none() && call.script.is_empty());
    }

    #[test]
    fn a_file_without_on_starts_on_everything_as_before() {
        let tests = parse_pipeline_definition(TESTS).unwrap();

        assert_eq!(tests.triggers(), Trigger::ALL.to_vec());
        assert!(tests.starts_on(Trigger::MergeRequest));
    }

    #[test]
    fn rendering_keeps_the_workflow_keys_and_reads_back_the_same() {
        let release = parse_pipeline_definition(RELEASE).unwrap();
        let yaml = render_pipeline_definition(&release).unwrap();

        assert!(yaml.starts_with("name: Release\non:\n- manual\n"), "{yaml}");
        assert!(!yaml.contains("image: ''"), "a call has no image: {yaml}");
        assert_eq!(parse_pipeline_definition(&yaml).unwrap(), release);
    }

    #[test]
    fn a_job_with_tags_can_do_without_an_image_to_run_on_a_machine() {
        let yaml =
            "stages: [a]\njobs:\n  sign:\n    stage: a\n    script: [make]\n    tags: [macos]\n";
        let definition = parse_pipeline_definition(yaml).unwrap();

        assert_eq!(definition.jobs["sign"].image, None);
        let rendered = render_pipeline_definition(&definition).unwrap();
        assert!(!rendered.contains("image"), "{rendered}");
        assert_eq!(parse_pipeline_definition(&rendered).unwrap(), definition);
    }

    #[test]
    fn a_job_that_runs_something_still_needs_its_image_and_its_script() {
        let missing = |yaml: &str| parse_pipeline_definition(yaml).unwrap_err().to_string();

        assert!(
            missing("stages: [a]\njobs:\n  x:\n    stage: a\n    script: [true]\n")
                .contains("missing field `image`")
        );
        assert!(
            missing("stages: [a]\njobs:\n  x:\n    stage: a\n    image: alpine\n")
                .contains("missing field `script`")
        );
        assert!(
            missing(
                "stages: [a]\njobs:\n  x:\n    stage: a\n    workflow: tests\n    image: alpine\n"
            )
            .contains("a job that calls a workflow has no `image` nor `script`")
        );
        assert!(
            missing("stages: [a]\njobs:\n  x:\n    stage: a\n    image: alpine\n    script: [true]\n    secrets: [A]\n")
                .contains("`with` and `secrets` go with `workflow`")
        );
    }

    #[test]
    fn refuses_workflow_keys_that_cant_work() {
        let refused = |head: &str| {
            let yaml = format!(
                "{head}\nstages: [a]\njobs:\n  x:\n    stage: a\n    image: alpine\n    script: [true]\n"
            );
            parse_pipeline_definition(&yaml).unwrap_err()
        };
        let workflow = |e: PipelineDefinitionError| match e {
            PipelineDefinitionError::InvalidWorkflow(reason) => reason,
            other => panic!("{other}"),
        };

        assert!(workflow(refused("on: []")).contains("`on` lists nothing"));
        assert!(
            refused("on: [nightly]")
                .to_string()
                .contains("unknown variant")
        );
        assert!(workflow(refused("name: ' '")).contains("`name` is empty"));
        assert!(workflow(refused("inputs: { 1bad: {} }")).contains("input '1bad'"));
        assert!(workflow(refused("inputs: { CI_X: {} }")).contains("set by FerrisGit"));
        assert!(
            workflow(refused("inputs: { A: { type: choice } }")).contains("lists its `options`")
        );
        assert!(
            workflow(refused(
                "inputs: { A: { type: choice, options: [x], default: y } }"
            ))
            .contains("not one of its `options`")
        );
        assert!(
            workflow(refused("inputs: { A: { type: boolean, default: maybe } }"))
                .contains("true or false")
        );
        assert!(workflow(refused("inputs: { A: { options: [x] } }")).contains("only a `choice`"));
        assert!(
            workflow(refused("inputs: { A: { required: true, default: x } }"))
                .contains("keep one of the two")
        );
        assert!(
            workflow(refused("inputs: { A: { default: [x] } }"))
                .contains("a text, a number or a boolean")
        );
    }

    #[test]
    fn refuses_a_call_that_cant_work() {
        let refused = |job: &str| {
            let yaml =
                format!("stages: [a]\njobs:\n  x:\n    stage: a\n    workflow: tests\n{job}");
            match parse_pipeline_definition(&yaml).unwrap_err() {
                PipelineDefinitionError::InvalidCall { reason, .. } => reason,
                other => panic!("{other}"),
            }
        };

        assert!(refused("    variables: { A: b }\n").contains("no `variables`, `tags` or `cache`"));
        assert!(refused("    rules: { manual: true }\n").contains("can't wait to be started"));
        assert!(refused("    with: { CI_A: b }\n").contains("set by FerrisGit"));
        assert!(refused("    secrets: [1A]\n").contains("can't name a variable"));
        let bad_key = parse_pipeline_definition(
            "stages: [a]\njobs:\n  x:\n    stage: a\n    workflow: Tests\n",
        );
        assert!(
            bad_key
                .unwrap_err()
                .to_string()
                .contains("can't name a workflow")
        );
        let slash = parse_pipeline_definition(
            "stages: [a]\njobs:\n  x:\n    stage: a\n    workflow: tests\n  y/z:\n    stage: a\n    image: alpine\n    script: [true]\n",
        );
        assert!(
            slash
                .unwrap_err()
                .to_string()
                .contains("no `/` in its job names")
        );
    }

    #[test]
    fn inputs_take_their_type_their_default_and_refuse_the_unknown() {
        let release = parse_pipeline_definition(RELEASE).unwrap();

        assert_eq!(
            release
                .resolve_inputs(&given(&[("version", "1.2.0")]))
                .unwrap(),
            given(&[
                ("dry_run", "false"),
                ("target", "staging"),
                ("version", "1.2.0")
            ])
        );
        assert_eq!(
            release.resolve_inputs(&given(&[])).unwrap_err(),
            "input 'version' is required"
        );
        assert_eq!(
            release
                .resolve_inputs(&given(&[("version", "1"), ("dry_run", "yes")]))
                .unwrap_err(),
            "input 'dry_run' is true or false, not 'yes'"
        );
        assert_eq!(
            release
                .resolve_inputs(&given(&[("version", "1"), ("target", "moon")]))
                .unwrap_err(),
            "input 'target' is one of staging, production, not 'moon'"
        );
        assert_eq!(
            release
                .resolve_inputs(&given(&[("version", "1"), ("TOKEN", "x")]))
                .unwrap_err(),
            "'TOKEN' is not an input of this workflow, which takes dry_run, target, version"
        );
        let tests = parse_pipeline_definition(TESTS).unwrap();
        assert_eq!(
            tests.resolve_inputs(&given(&[("ANY", "x")])).unwrap(),
            given(&[("ANY", "x")]),
            "a file without inputs takes any variable"
        );
    }

    #[test]
    fn a_workflow_file_is_named_by_its_key() {
        assert_eq!(workflow_key_of_file("release.yml"), Some("release"));
        assert_eq!(
            workflow_key_of_file("deploy-site.yaml"),
            Some("deploy-site")
        );
        assert_eq!(workflow_key_of_file("README.md"), None);
        assert_eq!(workflow_key_of_file("Release.yml"), None);
        assert_eq!(workflow_key_of_file(".yml"), None);
        assert_eq!(
            workflow_paths("tests"),
            [
                ".ferrisgit/workflows/tests.yml".to_string(),
                ".ferrisgit/workflows/tests.yaml".to_string()
            ]
        );
    }

    #[test]
    fn a_call_brings_the_jobs_of_its_workflow_in_their_order_and_what_needs_it_waits_for_all() {
        let release = parse_pipeline_definition(RELEASE).unwrap();
        let tests = parse_pipeline_definition(TESTS).unwrap();
        let event = RuleEvent::Tag("v1.2.0");
        let selected = select_jobs(&release, event, None);
        let called = BTreeMap::from([(
            "tests".to_string(),
            CalledWorkflow {
                definition: &tests,
                jobs: select_jobs(&tests, event, None),
                inputs: given(&[("SUITE", "full")]),
            },
        )]);

        let planned = expand_calls(&release, &selected, &called);

        let names: Vec<&str> = planned.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["tests/clippy", "tests/unit", "build"],
            "docs is for main only"
        );
        let unit = &planned[1];
        assert_eq!(unit.job.stage, "test", "the stage of the call");
        assert_eq!(
            unit.job.needs,
            vec!["tests/clippy".to_string()],
            "its own stages become needs"
        );
        assert_eq!(unit.job.variables, given(&[("SUITE", "full")]));
        assert_eq!(unit.secrets, Some(vec!["CODECOV_TOKEN".to_string()]));
        assert!(planned[0].job.needs.is_empty());
        assert_eq!(
            planned[2].job.needs,
            vec!["tests/clippy".to_string(), "tests/unit".to_string()]
        );
        assert_eq!(planned[2].secrets, None);
    }

    #[test]
    fn a_call_that_brings_nothing_leaves_out_what_needs_it() {
        let release = parse_pipeline_definition(RELEASE).unwrap();
        let tests = parse_pipeline_definition(TESTS).unwrap();
        let selected = select_jobs(&release, RuleEvent::Tag("v1"), None);
        let called = BTreeMap::from([(
            "tests".to_string(),
            CalledWorkflow {
                definition: &tests,
                jobs: BTreeMap::new(),
                inputs: BTreeMap::new(),
            },
        )]);

        assert!(expand_calls(&release, &selected, &called).is_empty());
    }

    #[test]
    fn the_first_jobs_of_a_call_wait_for_what_the_call_needs() {
        let caller = parse_pipeline_definition(
            "stages: [prepare, test]\njobs:\n  setup:\n    stage: prepare\n    image: a\n    script: [x]\n  tests:\n    stage: test\n    workflow: tests\n    needs: [setup]\n",
        )
        .unwrap();
        let tests = parse_pipeline_definition(TESTS).unwrap();
        let selected = select_jobs(&caller, RuleEvent::Branch("main"), None);
        let called = BTreeMap::from([(
            "tests".to_string(),
            CalledWorkflow {
                definition: &tests,
                jobs: select_jobs(&tests, RuleEvent::Branch("main"), None),
                inputs: BTreeMap::new(),
            },
        )]);

        let planned = expand_calls(&caller, &selected, &called);
        let needs = |name: &str| {
            planned
                .iter()
                .find(|p| p.name == name)
                .unwrap()
                .job
                .needs
                .clone()
        };

        assert_eq!(needs("tests/clippy"), vec!["setup".to_string()]);
        assert_eq!(needs("tests/docs"), vec!["tests/clippy".to_string()]);
        assert_eq!(
            planned.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["setup", "tests/clippy", "tests/docs", "tests/unit"]
        );
    }

    fn calling(jobs: Vec<(&str, JobDefinition)>) -> PipelineDefinition {
        PipelineDefinition {
            stages: vec!["build".to_string()],
            jobs: jobs
                .into_iter()
                .map(|(name, job)| (name.to_string(), job))
                .collect(),
            ..Default::default()
        }
    }

    fn call(needs: &[&str]) -> JobDefinition {
        JobDefinition {
            stage: "build".to_string(),
            workflow: Some("tests".to_string()),
            needs: needs.iter().map(|need| need.to_string()).collect(),
            ..Default::default()
        }
    }

    fn workflow_with(jobs: usize) -> PipelineDefinition {
        let job = JobDefinition {
            stage: "build".to_string(),
            image: Some("alpine".to_string()),
            script: vec!["true".to_string()],
            ..Default::default()
        };
        PipelineDefinition {
            jobs: (0..jobs)
                .map(|index| (format!("job{index}"), job.clone()))
                .collect(),
            ..calling(vec![])
        }
    }

    #[test]
    fn what_calls_stand_for_is_counted_before_they_are_replaced() {
        let none = BTreeMap::new();
        let problem = |caller: &PipelineDefinition,
                       workflow: &PipelineDefinition,
                       inputs: &BTreeMap<String, String>| {
            let calls = caller
                .jobs
                .keys()
                .map(|name| (name.as_str(), workflow, inputs));
            calls_problem(caller, calls)
        };
        let two = calling(vec![("a", call(&[])), ("b", call(&["a"]))]);
        assert_eq!(problem(&two, &workflow_with(MAX_JOBS / 2), &none), None);
        let refused = problem(&two, &workflow_with(MAX_JOBS / 2 + 1), &none).unwrap();
        assert!(refused.contains("502 jobs"), "{refused}");

        // Each job brought gets the inputs of its call.
        let inputs = BTreeMap::from([("TEXT".to_string(), "x".repeat(64 * 1024))]);
        assert_eq!(problem(&two, &workflow_with(10), &inputs), None);
        let refused = problem(&two, &workflow_with(100), &inputs).unwrap();
        assert!(refused.contains("8 MiB"), "{refused}");
    }

    #[test]
    fn a_need_named_twice_counts_once() {
        let caller = calling(vec![("a", call(&[])), ("b", call(&["a", "a", "a"]))]);
        let workflow = workflow_with(2);
        let selected: BTreeMap<&str, &JobDefinition> =
            caller.jobs.iter().map(|(n, j)| (n.as_str(), j)).collect();
        let called = caller
            .jobs
            .keys()
            .map(|name| {
                let called = CalledWorkflow {
                    definition: &workflow,
                    jobs: workflow.jobs.iter().map(|(n, j)| (n.as_str(), j)).collect(),
                    inputs: BTreeMap::new(),
                };
                (name.clone(), called)
            })
            .collect();

        let planned = expand_calls(&caller, &selected, &called);

        let last = planned.iter().find(|p| p.name == "b/job0").unwrap();
        assert_eq!(last.job.needs, ["a/job0", "a/job1"]);
    }
}
