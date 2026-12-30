use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::job_artifacts::ArtifactsDefinition;
use crate::pipeline_rules::JobRules;
use crate::workflow::{InputDefinition, Trigger, check_call};
use crate::yaml_budget;

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct PipelineDefinition {
    /// What the pipelines of this file are called. A workflow without one goes by its file's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What starts its pipelines; all of it when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<Vec<Trigger>>,
    /// What someone gives when starting it by hand, or a caller in `with`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, InputDefinition>,
    pub stages: Vec<String>,
    pub jobs: BTreeMap<String, JobDefinition>,
}

/// A job: a command run in an image or, without one, on the machine of a host runner; or, with `workflow`, the jobs of another workflow, which then has no `image` nor
/// `script`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "RawJobDefinition", into = "RawJobDefinition")]
pub struct JobDefinition {
    pub stage: String,
    pub image: Option<String>,
    pub script: Vec<String>,
    pub variables: BTreeMap<String, String>,
    pub needs: Vec<String>,
    pub tags: Vec<String>,
    pub cache: Vec<String>,
    /// The files the job keeps once it ends.
    pub artifacts: Option<ArtifactsDefinition>,
    pub rules: Option<JobRules>,
    /// The workflow this job runs in its place: the key of a file under `.ferrisgit/workflows/`.
    pub workflow: Option<String>,
    /// The inputs given to `workflow`.
    pub with: BTreeMap<String, String>,
    /// The CI variables of the repository the called workflow's jobs receive; they get no other.
    pub secrets: Vec<String>,
}

/// A job as the file writes it: `script` is required, and `image` too for a job without `tags`, unless it calls a
/// workflow, which has neither.
#[derive(Debug, Clone, Deserialize, Serialize)]
struct RawJobDefinition {
    stage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workflow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    script: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    variables: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    needs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cache: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    artifacts: Option<ArtifactsDefinition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rules: Option<JobRules>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    with: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    secrets: Vec<String>,
}

impl TryFrom<RawJobDefinition> for JobDefinition {
    type Error = String;

    fn try_from(raw: RawJobDefinition) -> Result<Self, String> {
        let (image, script) = match (&raw.workflow, raw.image, raw.script) {
            (Some(_), None, None) => (None, Vec::new()),
            (Some(_), _, _) => {
                return Err("a job that calls a workflow has no `image` nor `script`".to_string());
            }
            (None, None, _) if raw.tags.is_empty() => {
                return Err(
                    "missing field `image`: only a job with `tags` can do without, to run on the machine of a host runner"
                        .to_string(),
                );
            }
            (None, _, None) => return Err("missing field `script`".to_string()),
            (None, image, Some(script)) => (image, script),
        };
        if raw.workflow.is_none() && (!raw.with.is_empty() || !raw.secrets.is_empty()) {
            return Err("`with` and `secrets` go with `workflow`".to_string());
        }
        if raw.workflow.is_some() && raw.artifacts.is_some() {
            return Err("a job that calls a workflow has no `artifacts`".to_string());
        }
        Ok(Self {
            stage: raw.stage,
            image,
            script,
            variables: raw.variables,
            needs: raw.needs,
            tags: raw.tags,
            cache: raw.cache,
            artifacts: raw.artifacts,
            rules: raw.rules,
            workflow: raw.workflow,
            with: raw.with,
            secrets: raw.secrets,
        })
    }
}

impl From<JobDefinition> for RawJobDefinition {
    fn from(job: JobDefinition) -> Self {
        let calls = job.workflow.is_some();
        Self {
            stage: job.stage,
            workflow: job.workflow,
            image: job.image,
            script: (!calls).then_some(job.script),
            variables: job.variables,
            needs: job.needs,
            tags: job.tags,
            cache: job.cache,
            artifacts: job.artifacts,
            rules: job.rules,
            with: job.with,
            secrets: job.secrets,
        }
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq)]
pub enum PipelineDefinitionError {
    #[error("invalid YAML: {0}")]
    InvalidYaml(String),
    #[error("job '{job}' references stage '{stage}' which is not declared in `stages`")]
    UnknownStage { job: String, stage: String },
    #[error("job '{job}' has a `needs` entry '{dependency}' which is not a declared job")]
    UnknownDependency { job: String, dependency: String },
    #[error(
        "job '{job}' needs '{dependency}', but that job's stage does not come before '{job}''s own stage"
    )]
    NeedsMustPrecedeOwnStage { job: String, dependency: String },
    #[error("`needs` form a cycle: {}", describe_cycle(.jobs))]
    NeedsCycle { jobs: Vec<String> },
    #[error(
        "job '{job}' declares cache key '{key}', which is not valid: cache keys must be lowercase alphanumeric characters and hyphens only (matching `^[a-z0-9-]+$`)"
    )]
    InvalidCacheKey { job: String, key: String },
    #[error(
        "job '{job}' has an image that starts with `-`: Docker would read '{image}' as an option"
    )]
    InvalidImage { job: String, image: String },
    #[error("job '{job}' has invalid `artifacts`: {reason}")]
    InvalidArtifacts { job: String, reason: String },
    #[error("job '{job}' has invalid `rules`: {reason}")]
    InvalidRules { job: String, reason: String },
    #[error("job '{job}' can't call its workflow: {reason}")]
    InvalidCall { job: String, reason: String },
    #[error("{0}")]
    InvalidWorkflow(String),
    #[error("{0}")]
    TooLarge(String),
}

/// The jobs of a pipeline, those of the workflows it calls included.
pub const MAX_JOBS: usize = 500;
const MAX_STAGES: usize = 100;
/// The path patterns of every `rules: changes` together: each is compared with each changed file.
const MAX_CHANGES_PATTERNS: usize = 1000;
/// Each distinct key is a volume that stays on the cluster.
const MAX_CACHE_KEYS: usize = 20;
/// The name of a job or a stage. A job repeats the names of those it needs.
const MAX_NAME_CHARS: usize = 100;
/// Past this, the first problems are enough to go on with.
const MAX_PROBLEMS: usize = 100;

/// Renders a cycle as `a -> b -> a`.
fn describe_cycle(jobs: &[String]) -> String {
    let mut path: Vec<&str> = jobs.iter().map(String::as_str).collect();
    path.extend(jobs.first().map(String::as_str));
    path.join(" -> ")
}

/// The first `needs` cycle found, self-references included, as the jobs on it in `needs` order. Jobs are visited by
/// name so the result is stable. Dependencies are known to exist by then.
fn find_needs_cycle(jobs: &BTreeMap<String, JobDefinition>) -> Option<Vec<String>> {
    // Without calling itself: a chain of `needs` is as long as there are jobs.
    let mut done: BTreeSet<&str> = BTreeSet::new();
    for start in jobs.keys() {
        if done.contains(start.as_str()) {
            continue;
        }
        // The jobs from `start` to the one being looked at, with what is left of the `needs` of each.
        let mut path = vec![(start.as_str(), jobs[start].needs.iter())];
        let mut on_path: BTreeSet<&str> = [start.as_str()].into();
        while let Some((name, needs)) = path.last_mut() {
            let Some(dependency) = needs.next() else {
                done.insert(name);
                on_path.remove(name);
                path.pop();
                continue;
            };
            if on_path.contains(dependency.as_str()) {
                let start = path.iter().position(|(n, _)| n == dependency)?;
                return Some(path[start..].iter().map(|(n, _)| n.to_string()).collect());
            }
            if !done.contains(dependency.as_str()) {
                on_path.insert(dependency);
                path.push((dependency, jobs[dependency].needs.iter()));
            }
        }
    }
    None
}

fn is_valid_cache_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl JobDefinition {
    /// About what the job takes once stored, in bytes.
    pub(crate) fn weight(&self) -> usize {
        let artifacts = self.artifacts.iter().flat_map(|a| &a.paths);
        let texts = [&self.script, &self.needs, &self.tags, &self.cache]
            .into_iter()
            .flatten()
            .chain(artifacts)
            .chain(&self.image);
        weight_of(texts) + weight_of(self.variables.iter().flat_map(|(key, value)| [key, value]))
    }
}

pub(crate) fn weight_of<'a>(texts: impl IntoIterator<Item = &'a String>) -> usize {
    texts
        .into_iter()
        .map(|text| text.len() + size_of::<String>())
        .sum()
}

impl PipelineDefinition {
    fn check_size(&self) -> Option<PipelineDefinitionError> {
        let cache_keys: BTreeSet<&String> = self.jobs.values().flat_map(|job| &job.cache).collect();
        let long_name = self
            .jobs
            .keys()
            .chain(&self.stages)
            .find(|name| name.chars().count() > MAX_NAME_CHARS);
        if let Some(name) = long_name {
            let start: String = name.chars().take(20).collect();
            return Some(PipelineDefinitionError::TooLarge(format!(
                "the name '{start}…' is too long: {MAX_NAME_CHARS} characters is the most a job or a stage can have"
            )));
        }
        let patterns: usize = self
            .jobs
            .values()
            .filter_map(|job| job.rules.as_ref()?.changes.as_ref())
            .map(Vec::len)
            .sum();
        [
            (self.jobs.len(), MAX_JOBS, "jobs"),
            (self.stages.len(), MAX_STAGES, "stages"),
            (
                patterns,
                MAX_CHANGES_PATTERNS,
                "patterns in `rules: changes`",
            ),
            (cache_keys.len(), MAX_CACHE_KEYS, "cache keys"),
        ]
        .into_iter()
        .find(|(count, most, _)| count > most)
        .map(|(count, most, what)| {
            PipelineDefinitionError::TooLarge(format!(
                "the pipeline has {count} {what}, and {most} is the most it can have"
            ))
        })
    }
}

/// Every problem of a definition whose YAML is well formed, in the order `parse_pipeline_definition` would find them,
/// so the first one is the error the parser reports. The editor shows them all at once.
pub fn check_pipeline_definition(definition: &PipelineDefinition) -> Vec<PipelineDefinitionError> {
    // First, and alone: the other checks compare the jobs with one another.
    if let Some(problem) = definition.check_size() {
        return vec![problem];
    }
    let mut problems: Vec<PipelineDefinitionError> = Vec::new();
    let mut report = |problem: PipelineDefinitionError| {
        // A dependency in an undeclared stage is also reported for that job, and once is enough.
        if problems.len() < MAX_PROBLEMS && !problems.contains(&problem) {
            problems.push(problem);
        }
    };

    if let Some(problem) = definition.check_workflow_keys() {
        report(PipelineDefinitionError::InvalidWorkflow(problem));
    }
    let calls = definition.calls_workflows();
    for (job_name, job) in &definition.jobs {
        if let Some(reason) = check_call(job) {
            report(PipelineDefinitionError::InvalidCall {
                job: job_name.clone(),
                reason,
            });
        }
        if calls && job_name.contains('/') {
            report(PipelineDefinitionError::InvalidCall {
                job: job_name.clone(),
                reason: "a file that calls a workflow has no `/` in its job names, which name the jobs a call brings"
                    .to_string(),
            });
        }
        let job_stage_index = definition.stages.iter().position(|s| s == &job.stage);
        if job_stage_index.is_none() {
            report(PipelineDefinitionError::UnknownStage {
                job: job_name.clone(),
                stage: job.stage.clone(),
            });
        }
        for dependency in &job.needs {
            let Some(dependency_job) = definition.jobs.get(dependency) else {
                report(PipelineDefinitionError::UnknownDependency {
                    job: job_name.clone(),
                    dependency: dependency.clone(),
                });
                continue;
            };
            let Some(dependency_stage_index) = definition
                .stages
                .iter()
                .position(|s| s == &dependency_job.stage)
            else {
                report(PipelineDefinitionError::UnknownStage {
                    job: dependency.clone(),
                    stage: dependency_job.stage.clone(),
                });
                continue;
            };
            if job_stage_index.is_some_and(|index| dependency_stage_index > index) {
                report(PipelineDefinitionError::NeedsMustPrecedeOwnStage {
                    job: job_name.clone(),
                    dependency: dependency.clone(),
                });
            }
        }
        for cache_key in &job.cache {
            if !is_valid_cache_key(cache_key) {
                report(PipelineDefinitionError::InvalidCacheKey {
                    job: job_name.clone(),
                    key: cache_key.clone(),
                });
            }
        }
        if let Some(image) = job.image.as_ref().filter(|image| image.starts_with('-')) {
            report(PipelineDefinitionError::InvalidImage {
                job: job_name.clone(),
                image: image.clone(),
            });
        }
        if let Some(Err(reason)) = job.artifacts.as_ref().map(ArtifactsDefinition::check) {
            report(PipelineDefinitionError::InvalidArtifacts {
                job: job_name.clone(),
                reason,
            });
        }
        if let Some(Err(reason)) = job.rules.as_ref().map(JobRules::check) {
            report(PipelineDefinitionError::InvalidRules {
                job: job_name.clone(),
                reason,
            });
        }
    }

    // The cycle search follows `needs`, so it needs every dependency to exist.
    let all_dependencies_exist = !problems
        .iter()
        .any(|p| matches!(p, PipelineDefinitionError::UnknownDependency { .. }));
    if all_dependencies_exist && let Some(jobs) = find_needs_cycle(&definition.jobs) {
        problems.push(PipelineDefinitionError::NeedsCycle { jobs });
    }
    problems
}

/// Deeper `[`/`{` nesting than any pipeline needs. The YAML parser takes a time that grows with the square of it (about
/// twenty seconds for a 256 KiB file of nested brackets), so a file past it is refused before being parsed.
pub const MAX_FLOW_NESTING: usize = 64;

/// The deepest `[`/`{` nesting of a YAML text, ignoring quoted strings and comments. Inside a flow collection a bracket
/// is always structure (a plain scalar cannot contain one there). Outside, it only counts when it opens a value, so
/// that `echo [x]` in a command is not mistaken for nesting.
pub fn flow_nesting(yaml: &str) -> usize {
    let mut depth = 0usize;
    let mut deepest = 0usize;
    let mut quote: Option<char> = None;
    // At the start of a value: a line's first token, or after `- `, `? `, `: `, or `[`, `{`, `,` inside a collection.
    let mut value_start = true;
    // An indicator (`-`, `?`, `:`) just read: a space after it starts a value.
    let mut indicator = false;
    let mut previous = '\n';
    let mut chars = yaml.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(open) = quote {
            match c {
                // '' is an escaped quote inside a single-quoted string.
                '\'' if open == '\'' && chars.peek() == Some(&'\'') => {
                    chars.next();
                }
                '\\' if open == '"' => {
                    chars.next();
                }
                _ if c == open => quote = None,
                _ => {}
            }
            previous = c;
            continue;
        }
        match c {
            '\n' => {
                // A new line in block context starts a value again; inside a collection, the line break changes nothing.
                if depth == 0 {
                    value_start = true;
                }
                indicator = false;
            }
            ' ' | '\t' => {
                if indicator {
                    value_start = true;
                    indicator = false;
                }
            }
            '#' if previous.is_whitespace() => {
                while chars.peek().is_some_and(|&next| next != '\n') {
                    chars.next();
                }
            }
            '\'' | '"' if value_start => {
                quote = Some(c);
                value_start = false;
            }
            '[' | '{' if depth > 0 || value_start => {
                depth += 1;
                deepest = deepest.max(depth);
                value_start = true;
            }
            ']' | '}' if depth > 0 => {
                depth -= 1;
                value_start = false;
            }
            ',' if depth > 0 => value_start = true,
            ':' => indicator = true,
            '-' | '?' if value_start => indicator = true,
            _ => {
                value_start = false;
                indicator = false;
            }
        }
        previous = c;
    }
    deepest
}

/// Reads the YAML into a definition without any check, so that a file with wrong stages or dependencies can still be
/// opened and fixed in the editor.
pub fn read_pipeline_definition(yaml: &str) -> Result<PipelineDefinition, PipelineDefinitionError> {
    if flow_nesting(yaml) > MAX_FLOW_NESTING {
        return Err(PipelineDefinitionError::InvalidYaml(format!(
            "lists and maps are nested more than {MAX_FLOW_NESTING} levels deep"
        )));
    }
    let invalid = |e: serde_yaml_ng::Error| PipelineDefinitionError::InvalidYaml(e.to_string());
    yaml_budget::check(yaml).map_err(invalid)?;
    serde_yaml_ng::from_str(yaml).map_err(invalid)
}

pub fn parse_pipeline_definition(
    yaml: &str,
) -> Result<PipelineDefinition, PipelineDefinitionError> {
    let definition = read_pipeline_definition(yaml)?;
    match check_pipeline_definition(&definition).into_iter().next() {
        Some(problem) => Err(problem),
        None => Ok(definition),
    }
}

/// Things the server accepts but that are very likely mistakes. They are shown next to the problems and never block
/// anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineDefinitionWarning {
    EmptyImage { job: String },
    EmptyScript { job: String },
    DuplicateStage { stage: String },
}

pub fn pipeline_definition_warnings(
    definition: &PipelineDefinition,
) -> Vec<PipelineDefinitionWarning> {
    let mut warnings = Vec::new();
    let (mut seen, mut repeated) = (BTreeSet::new(), BTreeSet::new());
    for stage in &definition.stages {
        if !seen.insert(stage) && repeated.insert(stage) {
            warnings.push(PipelineDefinitionWarning::DuplicateStage {
                stage: stage.clone(),
            });
        }
    }
    for (name, job) in definition
        .jobs
        .iter()
        .filter(|(_, job)| job.workflow.is_none())
    {
        let no_image = match &job.image {
            Some(image) => image.trim().is_empty(),
            None => job.tags.is_empty(),
        };
        if no_image {
            warnings.push(PipelineDefinitionWarning::EmptyImage { job: name.clone() });
        }
        if job.script.iter().all(|line| line.trim().is_empty()) {
            warnings.push(PipelineDefinitionWarning::EmptyScript { job: name.clone() });
        }
    }
    warnings
}

/// The definition as YAML, jobs grouped by stage in the order of `stages` and by name within a stage, with empty
/// optional fields left out. Comments, anchors and formatting of an earlier file are lost: only what the parser reads
/// is written.
pub fn render_pipeline_definition(
    definition: &PipelineDefinition,
) -> Result<String, PipelineDefinitionError> {
    let invalid = |e: serde_yaml_ng::Error| PipelineDefinitionError::InvalidYaml(e.to_string());
    let stage_rank = |stage: &str| {
        definition
            .stages
            .iter()
            .position(|s| s == stage)
            .unwrap_or(usize::MAX)
    };
    let mut names: Vec<&String> = definition.jobs.keys().collect();
    names.sort_by_key(|name| (stage_rank(&definition.jobs[*name].stage), name.as_str()));

    let mut jobs = serde_yaml_ng::Mapping::new();
    for name in names {
        jobs.insert(
            serde_yaml_ng::Value::String(name.clone()),
            serde_yaml_ng::to_value(&definition.jobs[name]).map_err(invalid)?,
        );
    }
    let mut root = serde_yaml_ng::Mapping::new();
    if let Some(name) = &definition.name {
        root.insert(
            serde_yaml_ng::Value::String("name".to_string()),
            serde_yaml_ng::Value::String(name.clone()),
        );
    }
    if let Some(on) = &definition.on {
        root.insert(
            serde_yaml_ng::Value::String("on".to_string()),
            serde_yaml_ng::to_value(on).map_err(invalid)?,
        );
    }
    if !definition.inputs.is_empty() {
        root.insert(
            serde_yaml_ng::Value::String("inputs".to_string()),
            serde_yaml_ng::to_value(&definition.inputs).map_err(invalid)?,
        );
    }
    root.insert(
        serde_yaml_ng::Value::String("stages".to_string()),
        serde_yaml_ng::to_value(&definition.stages).map_err(invalid)?,
    );
    root.insert(
        serde_yaml_ng::Value::String("jobs".to_string()),
        serde_yaml_ng::Value::Mapping(jobs),
    );
    serde_yaml_ng::to_string(&serde_yaml_ng::Value::Mapping(root)).map_err(invalid)
}

const TOP_LEVEL_FIELDS: [&str; 5] = ["name", "on", "inputs", "stages", "jobs"];
const JOB_FIELDS: [&str; 12] = [
    "workflow",
    "with",
    "secrets",
    "stage",
    "image",
    "script",
    "variables",
    "needs",
    "tags",
    "cache",
    "artifacts",
    "rules",
];

/// The fields of a pipeline file that the parser does not read (`jobs.build.when`, `include`...), as dotted paths. An
/// editor that rewrites the file would drop them, so it has to warn first. Empty when the YAML does not parse.
pub fn ignored_pipeline_fields(yaml: &str) -> Vec<String> {
    if flow_nesting(yaml) > MAX_FLOW_NESTING {
        return Vec::new();
    }
    if yaml_budget::check(yaml).is_err() {
        return Vec::new();
    }
    let Ok(serde_yaml_ng::Value::Mapping(root)) = serde_yaml_ng::from_str(yaml) else {
        return Vec::new();
    };
    let key_name = |key: &serde_yaml_ng::Value| key.as_str().unwrap_or("?").to_string();
    let mut ignored = Vec::new();
    for (key, value) in &root {
        let name = key_name(key);
        if !TOP_LEVEL_FIELDS.contains(&name.as_str()) {
            ignored.push(name);
        } else if name == "jobs"
            && let serde_yaml_ng::Value::Mapping(jobs) = value
        {
            for (job_key, job) in jobs {
                if let serde_yaml_ng::Value::Mapping(fields) = job {
                    for field in fields.keys() {
                        let field = key_name(field);
                        if !JOB_FIELDS.contains(&field.as_str()) {
                            ignored.push(format!("jobs.{}.{field}", key_name(job_key)));
                        }
                    }
                }
            }
        }
    }
    ignored
}

/// Whether the file has YAML comments, which a rewrite would lose. It errs on the side of yes: a quoted ` #` counts
/// too, because a false alarm only costs a warning while a miss costs a comment.
pub fn has_yaml_comments(yaml: &str) -> bool {
    yaml.lines()
        .any(|line| line.trim_start().starts_with('#') || line.contains(" #"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_well_formed_pipeline_definition() {
        let yaml = r#"
stages: [build, test]
jobs:
  compile:
    stage: build
    image: rust:1.82
    script:
      - cargo build --release
    tags: [docker]
  unit-tests:
    stage: test
    image: rust:1.82
    script:
      - cargo test
    needs: [compile]
    variables:
      RUST_LOG: debug
"#;
        let definition = parse_pipeline_definition(yaml).unwrap();

        assert_eq!(definition.stages, vec!["build", "test"]);
        assert_eq!(definition.jobs.len(), 2);
        let unit_tests = &definition.jobs["unit-tests"];
        assert_eq!(unit_tests.needs, vec!["compile"]);
        assert_eq!(
            unit_tests.variables.get("RUST_LOG"),
            Some(&"debug".to_string())
        );
        assert_eq!(definition.jobs["compile"].tags, vec!["docker"]);
    }

    #[test]
    fn rejects_malformed_yaml() {
        let result = parse_pipeline_definition("not: [valid, pipeline");
        assert!(matches!(
            result,
            Err(PipelineDefinitionError::InvalidYaml(_))
        ));
    }

    #[test]
    fn rejects_a_job_whose_stage_is_not_declared() {
        let yaml = r#"
stages: [build]
jobs:
  compile:
    stage: nonexistent
    image: rust:1.82
    script: ["cargo build"]
"#;
        let result = parse_pipeline_definition(yaml);
        assert_eq!(
            result,
            Err(PipelineDefinitionError::UnknownStage {
                job: "compile".to_string(),
                stage: "nonexistent".to_string()
            })
        );
    }

    #[test]
    fn rejects_a_needs_reference_to_an_undeclared_job() {
        let yaml = r#"
stages: [build]
jobs:
  compile:
    stage: build
    image: rust:1.82
    script: ["cargo build"]
    needs: [ghost]
"#;
        let result = parse_pipeline_definition(yaml);
        assert_eq!(
            result,
            Err(PipelineDefinitionError::UnknownDependency {
                job: "compile".to_string(),
                dependency: "ghost".to_string()
            })
        );
    }

    #[test]
    fn rejects_a_needs_reference_to_a_job_in_a_later_stage() {
        let yaml = r#"
stages: [build, test]
jobs:
  compile:
    stage: build
    image: rust:1.82
    script: ["cargo build"]
    needs: [unit-tests]
  unit-tests:
    stage: test
    image: rust:1.82
    script: ["cargo test"]
"#;
        let result = parse_pipeline_definition(yaml);
        assert_eq!(
            result,
            Err(PipelineDefinitionError::NeedsMustPrecedeOwnStage {
                job: "compile".to_string(),
                dependency: "unit-tests".to_string()
            })
        );
    }

    fn pipeline_of(stages: &[&str], jobs: &[(&str, &str, &[&str])]) -> String {
        let mut yaml = format!("stages: [{}]\njobs:\n", stages.join(", "));
        for (name, stage, needs) in jobs {
            yaml.push_str(&format!(
                "  {name}:\n    stage: {stage}\n    image: alpine\n    script: [\"true\"]\n    needs: [{}]\n",
                needs.join(", ")
            ));
        }
        yaml
    }

    #[test]
    fn rejects_a_job_that_needs_itself() {
        let yaml = pipeline_of(&["build"], &[("loop", "build", &["loop"])]);
        assert_eq!(
            parse_pipeline_definition(&yaml),
            Err(PipelineDefinitionError::NeedsCycle {
                jobs: vec!["loop".to_string()]
            })
        );
    }

    #[test]
    fn rejects_two_jobs_of_the_same_stage_that_need_each_other() {
        let yaml = pipeline_of(
            &["build"],
            &[("a", "build", &["b"]), ("b", "build", &["a"])],
        );
        let error = parse_pipeline_definition(&yaml).unwrap_err();
        assert_eq!(
            error,
            PipelineDefinitionError::NeedsCycle {
                jobs: vec!["a".to_string(), "b".to_string()]
            }
        );
        assert!(error.to_string().contains("a -> b -> a"));
    }

    #[test]
    fn rejects_an_indirect_cycle_and_names_only_the_jobs_on_it() {
        // `entry` leads into the cycle b -> c -> d -> b but isn't part of it.
        let yaml = pipeline_of(
            &["build"],
            &[
                ("entry", "build", &["b"]),
                ("b", "build", &["c"]),
                ("c", "build", &["d"]),
                ("d", "build", &["b"]),
            ],
        );
        assert_eq!(
            parse_pipeline_definition(&yaml),
            Err(PipelineDefinitionError::NeedsCycle {
                jobs: vec!["b".to_string(), "c".to_string(), "d".to_string()]
            })
        );
    }

    #[test]
    fn accepts_a_diamond_of_needs_which_is_not_a_cycle() {
        let yaml = pipeline_of(
            &["build", "test"],
            &[
                ("root", "build", &[]),
                ("left", "build", &["root"]),
                ("right", "build", &["root"]),
                ("join", "test", &["left", "right"]),
            ],
        );
        assert!(parse_pipeline_definition(&yaml).is_ok());
    }

    #[test]
    fn defaults_are_applied_for_omitted_optional_fields() {
        let yaml = r#"
stages: [build]
jobs:
  compile:
    stage: build
    image: rust:1.82
    script: ["cargo build"]
"#;
        let definition = parse_pipeline_definition(yaml).unwrap();
        let job = &definition.jobs["compile"];
        assert!(job.variables.is_empty());
        assert!(job.needs.is_empty());
        assert!(job.tags.is_empty());
    }

    #[test]
    fn rejects_when_dependency_job_has_an_undeclared_stage() {
        // 'a' depends on 'z', whose stage isn't declared: the error should name 'z', not panic.
        let yaml = r#"
stages: [build]
jobs:
  a:
    stage: build
    image: rust:1.82
    script: ["cargo build"]
    needs: [z]
  z:
    stage: nonexistent
    image: rust:1.82
    script: ["cargo test"]
"#;
        let result = parse_pipeline_definition(yaml);
        assert_eq!(
            result,
            Err(PipelineDefinitionError::UnknownStage {
                job: "z".to_string(),
                stage: "nonexistent".to_string()
            })
        );
    }

    #[test]
    fn a_job_can_declare_cache_keys() {
        let yaml = r#"
stages: [build]
jobs:
  compile:
    stage: build
    image: rust:1.82
    script: ["cargo build"]
    cache: ["cargo-registry", "target-dir"]
"#;
        let definition = parse_pipeline_definition(yaml).unwrap();
        assert_eq!(
            definition.jobs["compile"].cache,
            vec!["cargo-registry".to_string(), "target-dir".to_string()]
        );
    }

    #[test]
    fn a_job_keeps_artifacts_that_render_back_the_same() {
        let yaml = r#"
stages: [build]
jobs:
  compile:
    stage: build
    image: rust:1.82
    script: ["cargo build"]
    artifacts:
      paths: [target/release/app, "reports/*.xml"]
      expire_in: 1 week
      when: always
"#;
        let definition = parse_pipeline_definition(yaml).unwrap();
        let artifacts = definition.jobs["compile"].artifacts.as_ref().unwrap();
        assert_eq!(artifacts.paths, ["target/release/app", "reports/*.xml"]);
        assert_eq!(artifacts.spec().expire_in_seconds, 7 * 24 * 3600);
        let rendered = render_pipeline_definition(&definition).unwrap();
        assert_eq!(parse_pipeline_definition(&rendered).unwrap(), definition);
    }

    #[test]
    fn artifacts_that_leave_the_workspace_or_never_expire_are_refused() {
        for (artifacts, reason) in [
            (
                "{ paths: [../secret] }",
                "'../secret': it can't use . or ..",
            ),
            ("{ paths: [] }", "`paths` names no file"),
            ("{ paths: [dist], expire_in: never }", "expire_in"),
            ("{ paths: [dist], untracked: true }", "untracked"),
        ] {
            let yaml = format!(
                "stages: [build]\njobs:\n  compile:\n    stage: build\n    image: rust:1.82\n    script: [\"cargo build\"]\n    artifacts: {artifacts}\n"
            );
            let error = parse_pipeline_definition(&yaml).unwrap_err().to_string();
            assert!(error.contains(reason), "{artifacts}: {error}");
        }
    }

    #[test]
    fn cache_defaults_to_empty_when_omitted() {
        let yaml = r#"
stages: [build]
jobs:
  compile:
    stage: build
    image: rust:1.82
    script: ["cargo build"]
"#;
        let definition = parse_pipeline_definition(yaml).unwrap();
        assert!(definition.jobs["compile"].cache.is_empty());
    }

    #[test]
    fn rejects_a_cache_key_with_characters_that_would_collide_after_pvc_name_sanitization() {
        // Both names sanitize to the same PVC name (`cache::pvc_name`) but mount at different paths, so the caches would
        // silently collide.
        let yaml = r#"
stages: [build]
jobs:
  compile:
    stage: build
    image: rust:1.82
    script: ["cargo build"]
    cache: ["Cargo Registry/v2"]
"#;
        let result = parse_pipeline_definition(yaml);
        assert_eq!(
            result,
            Err(PipelineDefinitionError::InvalidCacheKey {
                job: "compile".to_string(),
                key: "Cargo Registry/v2".to_string()
            })
        );
    }

    #[test]
    fn the_repositorys_own_ci_file_is_a_valid_pipeline_definition() {
        let definition =
            parse_pipeline_definition(include_str!("../../../.ferrisgit-ci.yml")).unwrap();
        assert_eq!(definition.stages, vec!["check", "test", "build"]);
        assert_eq!(definition.jobs.len(), 10);
        assert_eq!(
            definition.jobs["rust-test"].needs,
            vec!["rust-format", "rust-clippy"]
        );
    }

    #[test]
    fn a_valid_lowercase_alphanumeric_hyphenated_cache_key_still_parses_fine() {
        let yaml = r#"
stages: [build]
jobs:
  compile:
    stage: build
    image: rust:1.82
    script: ["cargo build"]
    cache: ["cargo-registry-v2", "target-dir"]
"#;
        let definition = parse_pipeline_definition(yaml).unwrap();
        assert_eq!(
            definition.jobs["compile"].cache,
            vec!["cargo-registry-v2".to_string(), "target-dir".to_string()]
        );
    }

    fn job(stage: &str, needs: &[&str]) -> JobDefinition {
        JobDefinition {
            stage: stage.to_string(),
            image: Some("rust:1".to_string()),
            script: vec!["cargo build".to_string()],
            variables: BTreeMap::new(),
            needs: needs.iter().map(|n| n.to_string()).collect(),
            tags: Vec::new(),
            cache: Vec::new(),
            rules: None,
            ..JobDefinition::default()
        }
    }

    fn definition(stages: &[&str], jobs: Vec<(&str, JobDefinition)>) -> PipelineDefinition {
        PipelineDefinition {
            stages: stages.iter().map(|s| s.to_string()).collect(),
            jobs: jobs.into_iter().map(|(n, j)| (n.to_string(), j)).collect(),
            ..PipelineDefinition::default()
        }
    }

    #[test]
    fn check_reports_every_problem_and_the_parser_keeps_reporting_the_first() {
        let broken = definition(
            &["build", "test"],
            vec![
                ("a", job("nowhere", &[])),
                ("b", job("build", &["ghost"])),
                (
                    "c",
                    JobDefinition {
                        cache: vec!["Bad Key".to_string()],
                        ..job("build", &["d"])
                    },
                ),
                ("d", job("test", &[])),
            ],
        );

        let problems = check_pipeline_definition(&broken);

        assert_eq!(
            problems,
            vec![
                PipelineDefinitionError::UnknownStage {
                    job: "a".into(),
                    stage: "nowhere".into()
                },
                PipelineDefinitionError::UnknownDependency {
                    job: "b".into(),
                    dependency: "ghost".into()
                },
                PipelineDefinitionError::NeedsMustPrecedeOwnStage {
                    job: "c".into(),
                    dependency: "d".into()
                },
                PipelineDefinitionError::InvalidCacheKey {
                    job: "c".into(),
                    key: "Bad Key".into()
                },
            ],
            "in the order the parser would meet them, and no cycle search while a dependency is missing"
        );
        let yaml = render_pipeline_definition(&broken).unwrap();
        assert_eq!(parse_pipeline_definition(&yaml), Err(problems[0].clone()));
    }

    #[test]
    fn check_reports_a_cycle_once_the_dependencies_exist() {
        let cyclic = definition(
            &["build"],
            vec![("a", job("build", &["b"])), ("b", job("build", &["a"]))],
        );

        let problems = check_pipeline_definition(&cyclic);

        assert_eq!(
            problems,
            vec![PipelineDefinitionError::NeedsCycle {
                jobs: vec!["a".into(), "b".into()]
            }]
        );
    }

    #[test]
    fn an_undeclared_stage_of_a_dependency_is_reported_once() {
        let d = definition(
            &["build"],
            vec![("a", job("build", &["b"])), ("b", job("nowhere", &[]))],
        );

        let problems = check_pipeline_definition(&d);

        assert_eq!(
            problems,
            vec![PipelineDefinitionError::UnknownStage {
                job: "b".into(),
                stage: "nowhere".into()
            }]
        );
    }

    #[test]
    fn check_accepts_a_valid_definition() {
        let d = definition(
            &["build", "test"],
            vec![("a", job("build", &[])), ("b", job("test", &["a"]))],
        );

        assert!(check_pipeline_definition(&d).is_empty());
    }

    #[test]
    fn rendering_groups_jobs_by_stage_then_name_and_leaves_empty_fields_out() {
        let d = definition(
            &["build", "test"],
            vec![
                ("zeta", job("build", &[])),
                ("alpha", job("test", &["zeta"])),
                ("beta", job("build", &[])),
            ],
        );

        let yaml = render_pipeline_definition(&d).unwrap();

        assert_eq!(
            yaml,
            "stages:\n- build\n- test\njobs:\n  beta:\n    stage: build\n    image: rust:1\n    script:\n    - cargo build\n  zeta:\n    stage: build\n    image: rust:1\n    script:\n    - cargo build\n  alpha:\n    stage: test\n    image: rust:1\n    script:\n    - cargo build\n    needs:\n    - zeta\n"
        );
        assert!(!yaml.contains("variables") && !yaml.contains("tags") && !yaml.contains("cache"));
    }

    #[test]
    fn what_is_rendered_parses_back_to_the_same_definition() {
        let mut tricky = job("build", &[]);
        tricky.script = vec![
            "echo \"a: b # not a comment\"".to_string(),
            "- starts with a dash".to_string(),
            "true".to_string(),
            "multi word | pipe > redirect".to_string(),
        ];
        tricky.variables.insert("PLAIN".into(), "yes".into());
        tricky.variables.insert("NUMBER".into(), "007".into());
        tricky.tags = vec!["docker".into()];
        tricky.cache = vec!["cargo-registry".into()];
        let d = definition(&["build"], vec![("tricky", tricky)]);

        let yaml = render_pipeline_definition(&d).unwrap();

        assert_eq!(parse_pipeline_definition(&yaml).unwrap(), d, "{yaml}");
    }

    #[test]
    fn the_repositorys_own_ci_file_survives_a_render() {
        let original =
            parse_pipeline_definition(include_str!("../../../.ferrisgit-ci.yml")).unwrap();

        let yaml = render_pipeline_definition(&original).unwrap();

        assert_eq!(parse_pipeline_definition(&yaml).unwrap(), original);
        assert_eq!(
            render_pipeline_definition(&parse_pipeline_definition(&yaml).unwrap()).unwrap(),
            yaml,
            "rendering is stable"
        );
    }

    #[test]
    fn warnings_flag_an_empty_image_an_empty_script_and_a_repeated_stage() {
        let mut blank = job("build", &[]);
        blank.image = Some("  ".to_string());
        blank.script = vec![String::new(), "  ".to_string()];
        let d = definition(&["build", "test", "build"], vec![("blank", blank)]);

        let warnings = pipeline_definition_warnings(&d);

        assert_eq!(
            warnings,
            vec![
                PipelineDefinitionWarning::DuplicateStage {
                    stage: "build".into()
                },
                PipelineDefinitionWarning::EmptyImage {
                    job: "blank".into()
                },
                PipelineDefinitionWarning::EmptyScript {
                    job: "blank".into()
                },
            ]
        );
        assert!(
            pipeline_definition_warnings(&definition(&["a"], vec![("ok", job("a", &[]))]))
                .is_empty()
        );
    }

    #[test]
    fn fields_the_parser_does_not_read_are_listed_by_path() {
        let yaml = r#"
include: other.yml
stages: [build]
jobs:
  compile:
    stage: build
    image: rust:1
    script: [cargo build]
    when: manual
    retry: 2
"#;

        assert_eq!(
            ignored_pipeline_fields(yaml),
            vec![
                "include".to_string(),
                "jobs.compile.when".to_string(),
                "jobs.compile.retry".to_string()
            ]
        );
        assert!(ignored_pipeline_fields(include_str!("../../../.ferrisgit-ci.yml")).is_empty());
        assert!(ignored_pipeline_fields("not: [valid").is_empty());
    }

    #[test]
    fn comments_are_noticed_when_they_start_a_line_or_follow_a_value() {
        assert!(has_yaml_comments("# build\nstages: [a]"));
        assert!(has_yaml_comments("stages: [a] # the only one"));
        assert!(has_yaml_comments("jobs:\n    # indented\n  a: {}"));
        assert!(!has_yaml_comments(
            "stages: [a]\njobs:\n  a:\n    image: rust:1#2"
        ));
    }

    #[test]
    fn measures_the_nesting_of_lists_and_maps_and_nothing_else() {
        assert_eq!(
            flow_nesting("stages: [build, test]\njobs: {a: {b: [1]}}\n"),
            3
        );
        // Brackets in quoted strings, comments and commands are not nesting.
        assert_eq!(
            flow_nesting(
                "script:\n  - echo [x] {y}\n  - 'a [[[ b'\n  - \"c {{{ \\\" d\"\n# [[[[\n"
            ),
            0
        );
        assert_eq!(flow_nesting("a: 'it''s [' \nb: [[1]]\n"), 2);
    }

    #[test]
    fn cannot_be_fooled_by_closing_brackets_hidden_in_strings() {
        let yaml = format!("stages: {}x\n", "[\"]\", ".repeat(100));
        assert_eq!(flow_nesting(&yaml), 100);
    }

    #[test]
    fn refuses_nesting_deeper_than_any_pipeline_before_parsing_it() {
        let deep = format!(
            "stages: {}x{}\njobs: {{}}\n",
            "[".repeat(100_000),
            "]".repeat(100_000)
        );
        let started = std::time::Instant::now();

        let refused = read_pipeline_definition(&deep);

        assert!(
            matches!(refused, Err(PipelineDefinitionError::InvalidYaml(message)) if message.contains("nested more than 64"))
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert!(ignored_pipeline_fields(&deep).is_empty());
        let fine = format!(
            "stages: [build]\njobs:\n  a:\n    stage: build\n    image: x\n    script: [{}1{}]\n",
            "[".repeat(10),
            "]".repeat(10)
        );
        assert!(
            read_pipeline_definition(&fine)
                .is_err_and(|error| !error.to_string().contains("nested"))
        );
    }

    #[test]
    fn an_image_that_docker_would_read_as_an_option_is_refused() {
        let yaml = "stages: [build]\njobs:\n  compile:\n    stage: build\n    image: --volume=/:/host\n    script: [id]\n";
        assert_eq!(
            parse_pipeline_definition(yaml).unwrap_err(),
            PipelineDefinitionError::InvalidImage {
                job: "compile".into(),
                image: "--volume=/:/host".into()
            }
        );
    }

    #[test]
    fn a_pipeline_with_too_much_in_it_is_refused_before_the_other_checks() {
        let refused = |definition: &PipelineDefinition| {
            let problems = check_pipeline_definition(definition);
            matches!(problems.as_slice(), [PipelineDefinitionError::TooLarge(_)])
        };
        let mut large = definition(&["build"], vec![]);
        for index in 0..MAX_JOBS {
            large.jobs.insert(format!("job{index}"), job("build", &[]));
        }
        assert!(!refused(&large));
        large
            .jobs
            .insert("one-more".to_string(), job("nowhere", &[]));
        assert!(refused(&large));

        let mut keys = job("build", &[]);
        keys.cache = (0..MAX_CACHE_KEYS).map(|i| format!("key{i}")).collect();
        let mut cached = definition(&["build"], vec![("a", keys.clone()), ("b", keys)]);
        assert!(!refused(&cached), "a key shared by two jobs is one key");
        cached
            .jobs
            .get_mut("b")
            .unwrap()
            .cache
            .push("other".to_string());
        assert!(refused(&cached));

        let long = "é".repeat(MAX_NAME_CHARS + 1);
        assert!(refused(&definition(
            &["build"],
            vec![(&long, job("build", &[]))]
        )));
        assert!(refused(&definition(
            &["build", &long],
            vec![("a", job("build", &[]))]
        )));

        let stages: Vec<String> = (0..=MAX_STAGES).map(|i| format!("s{i}")).collect();
        let stages: Vec<&str> = stages.iter().map(String::as_str).collect();
        assert!(refused(&definition(&stages, vec![("a", job("s0", &[]))])));
    }

    #[test]
    fn a_long_chain_of_needs_is_followed_to_its_cycle() {
        let last = MAX_JOBS - 1;
        let mut chain = definition(&["build"], vec![]);
        for index in 0..=last {
            let need = format!("job{}", if index == last { last - 1 } else { index + 1 });
            chain
                .jobs
                .insert(format!("job{index}"), job("build", &[&need]));
        }

        let problems = check_pipeline_definition(&chain);

        let [PipelineDefinitionError::NeedsCycle { jobs }] = problems.as_slice() else {
            panic!("{problems:?}");
        };
        assert_eq!(jobs.len(), 2, "{jobs:?}");
    }

    #[test]
    fn a_file_whose_aliases_stand_for_too_much_is_invalid() {
        let mut yaml = "l0: &l0 [a, a, a, a, a, a, a, a, a, a]\n".to_string();
        for level in 1..6 {
            let before = vec![format!("*l{}", level - 1); 10].join(", ");
            yaml.push_str(&format!("l{level}: &l{level} [{before}]\n"));
        }
        let small = format!(
            "stages: [build]\nname: &name {}\njobs: {{a: {{stage: build, image: b, script: [{}]}}}}",
            "n".repeat(100_000),
            vec!["*name"; 100].join(", ")
        );
        for yaml in [&yaml, &small] {
            assert!(matches!(
                parse_pipeline_definition(yaml),
                Err(PipelineDefinitionError::InvalidYaml(_))
            ));
        }
        assert!(ignored_pipeline_fields(&yaml).is_empty());
    }
}
