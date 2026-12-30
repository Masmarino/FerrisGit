use async_trait::async_trait;
use ferrisgit_domain::job::{Job, JobStatus};
use ferrisgit_domain::job_execution::JobExecutionPort;
use ferrisgit_domain::settings::{ExecutionEngine, RepositorySettings, SystemSettings};
use ferrisgit_domain::user::User;

use super::*;
use crate::test_support::{
    FakeEvents, FakeExecution, FakeFileReader, FakeJobs, FakeNotifications, FakePipelines,
    FakeRepositories, FakeRepositorySettings, FakeSystemSettings, FakeUsers, FakeWebhooks,
};
use crate::use_cases::fixtures::{repository, system_settings, user};

const COMPILE_ONLY_YAML: &[u8] = b"stages: [build]\njobs:\n  compile:\n    stage: build\n    image: rust:1.82\n    script: [\"cargo build\"]\n";

/// What a test can change: the pipeline file in the commit, CI on or off, the active engine and, unless `executor`
/// replaces it, a recording `FakeExecution` behind both engines.
struct Config {
    file: Option<Vec<u8>>,
    ci_enabled: bool,
    engine: ExecutionEngine,
    executor: Option<Arc<dyn JobExecutionPort>>,
}

impl Config {
    fn with_file(file: &[u8]) -> Self {
        Self {
            file: Some(file.to_vec()),
            ci_enabled: true,
            engine: ExecutionEngine::DockerRunners,
            executor: None,
        }
    }
}

struct Setup {
    use_case: CreatePipelineUseCase,
    repository_id: Uuid,
    pipelines: Arc<FakePipelines>,
    jobs: Arc<FakeJobs>,
    events: Arc<FakeEvents>,
    execution: Arc<FakeExecution>,
    notifications: Arc<FakeNotifications>,
}

fn setup(config: Config) -> Setup {
    let repo = repository(Uuid::new_v4());
    let repository_id = repo.id;
    // The failure notification looks the owner up by `repo.owner_id`, so seed that exact id.
    let owner = User {
        id: repo.owner_id,
        ..user("florian")
    };
    let pipelines = Arc::new(FakePipelines::empty());
    let jobs = Arc::new(FakeJobs::empty());
    let events = Arc::new(FakeEvents::new());
    let execution = Arc::new(FakeExecution::new());
    let notifications = Arc::new(FakeNotifications::empty());
    let executor = config.executor.unwrap_or_else(|| execution.clone());
    let use_case = CreatePipelineUseCase::new(
        Arc::new(FakeRepositorySettings::new(RepositorySettings {
            repository_id,
            pipeline_file_path: ".ferrisgit-ci.yml".to_string(),
            ci_enabled: config.ci_enabled,
            required_approvals: 0,
            pipeline_must_succeed: false,
            default_merge_method: Default::default(),
        })),
        Arc::new(FakeSystemSettings::new(SystemSettings {
            execution_engine: config.engine,
            ..system_settings()
        })),
        pipelines.clone(),
        jobs.clone(),
        Arc::new(FakeFileReader::new(config.file)),
        events.clone(),
        Arc::new(JobExecutionResolver::new(executor.clone(), executor)),
        Arc::new(FakeRepositories::new(vec![repo])),
        Arc::new(FakeUsers::new(vec![owner])),
        notifications.clone(),
        Arc::new(FakeWebhooks::default()),
        Arc::new(crate::use_cases::fixtures::no_protections()),
    );
    Setup {
        use_case,
        repository_id,
        pipelines,
        jobs,
        events,
        execution,
        notifications,
    }
}

fn setup_with_file(file: Option<Vec<u8>>) -> Setup {
    setup(Config {
        file,
        ..Config::with_file(b"")
    })
}

fn pushed_branch(name: &str) -> PipelineTrigger {
    PipelineTrigger::Branch {
        name: name.to_string(),
        previous_sha: Some("before".to_string()),
    }
}

async fn run(setup: &Setup, trigger: PipelineTrigger) -> Option<Pipeline> {
    setup
        .use_case
        .execute(
            setup.repository_id,
            "path",
            "abc123",
            Uuid::new_v4(),
            trigger,
        )
        .await
        .unwrap()
        .into_iter()
        .next()
}

async fn push(setup: &Setup) -> Option<Pipeline> {
    run(setup, pushed_branch("main")).await
}

fn merge_request_trigger() -> PipelineTrigger {
    PipelineTrigger::MergeRequest {
        run: MergeRequestPipeline {
            merge_request_id: Uuid::new_v4(),
            source_sha: "tip".to_string(),
        },
        target_sha: "base".to_string(),
    }
}

fn job_names(setup: &Setup) -> Vec<String> {
    setup.jobs.snapshot().into_iter().map(|j| j.name).collect()
}

/// `build` has the given rules, `deploy` needs it, and `always` has neither.
fn file_with_rules(rules: &str) -> Vec<u8> {
    format!(
            "stages: [build, deploy]\njobs:\n  always:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n  build:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {rules}\n  deploy:\n    stage: deploy\n    image: alpine\n    script: [\"true\"]\n    needs: [build]\n"
        )
        .into_bytes()
}

#[tokio::test]
async fn the_rules_decide_which_jobs_each_kind_of_pipeline_gets() {
    let file = file_with_rules("{branches: ['release/*'], tags: ['v*']}");
    let with_build = vec!["always", "build", "deploy"];
    let without_build = vec!["always"];
    for (trigger, expected) in [
        (pushed_branch("release/1"), &with_build),
        (pushed_branch("main"), &without_build),
        (
            PipelineTrigger::Tag {
                name: "v1".to_string(),
            },
            &with_build,
        ),
        (
            PipelineTrigger::Tag {
                name: "nightly".to_string(),
            },
            &without_build,
        ),
        (merge_request_trigger(), &without_build),
    ] {
        let setup = setup(Config::with_file(&file));

        run(&setup, trigger.clone()).await.expect("a pipeline");

        assert_eq!(&job_names(&setup), expected, "{trigger:?}");
    }
}

#[tokio::test]
async fn a_job_left_out_is_never_submitted_and_the_stage_after_it_can_still_run() {
    let yaml = b"stages: [build, test]\njobs:\n  skipped:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n  unit:\n    stage: test\n    image: alpine\n    script: [\"true\"]\n";
    let setup = setup(Config::with_file(yaml));

    push(&setup).await.unwrap();

    let jobs = setup.jobs.snapshot();
    assert_eq!(job_names(&setup), vec!["unit"]);
    assert_eq!(
        setup.execution.submitted(),
        vec![jobs[0].id],
        "no job of an earlier stage is left to wait for"
    );
}

#[tokio::test]
async fn a_push_that_leaves_no_job_creates_no_pipeline() {
    let yaml = b"stages: [build]\njobs:\n  release:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n";
    let setup = setup(Config::with_file(yaml));

    assert!(push(&setup).await.is_none());

    assert!(setup.pipelines.snapshot().is_empty());
    assert!(setup.events.pipeline_events().is_empty());
}

#[tokio::test]
async fn a_merge_request_that_leaves_no_job_gets_a_pipeline_that_has_already_succeeded() {
    let yaml = b"stages: [build]\njobs:\n  release:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n";
    let setup = setup(Config::with_file(yaml));

    let pipeline = run(&setup, merge_request_trigger()).await.unwrap();

    assert_eq!(pipeline.status, PipelineStatus::Success);
    assert!(pipeline.merge_request.is_some());
    assert_eq!(
        setup.pipelines.snapshot()[0].status,
        PipelineStatus::Success
    );
    assert!(setup.jobs.snapshot().is_empty());
    let events = setup.events.pipeline_events();
    let (_, PipelineEvent::StatusChanged { status }) = &events[0];
    assert_eq!(*status, PipelineStatus::Success);
    assert!(setup.notifications.snapshot().is_empty());
}

#[tokio::test]
async fn invalid_rules_make_the_pipeline_fail_with_their_message() {
    let setup = setup(Config::with_file(&file_with_rules("{tags: []}")));

    let pipeline = push(&setup).await.unwrap();

    assert_eq!(pipeline.status, PipelineStatus::Failed);
    assert_eq!(
        pipeline.error.as_deref(),
        Some("job 'build' has invalid `rules`: `tags` is empty")
    );
    assert!(setup.jobs.snapshot().is_empty());
}

#[tokio::test]
async fn an_unknown_key_in_the_rules_makes_the_pipeline_fail_too() {
    let setup = setup(Config::with_file(&file_with_rules("{branch: [main]}")));

    let pipeline = push(&setup).await.unwrap();

    assert_eq!(pipeline.status, PipelineStatus::Failed);
    let error = pipeline.error.unwrap();
    assert!(error.contains("unknown field `branch`"), "{error}");
}

/// A `Setup` around a file reader the test keeps, to see what it was asked to compare.
fn setup_with_changed_paths(paths: &[&str]) -> (Setup, CreatePipelineUseCase, Arc<FakeFileReader>) {
    let setup = setup(Config::with_file(b""));
    let reader = Arc::new(
        FakeFileReader::new(Some(file_with_rules("{changes: ['src/**']}")))
            .with_changed_paths(paths),
    );
    let use_case = CreatePipelineUseCase::new(
        Arc::new(FakeRepositorySettings::new(RepositorySettings {
            repository_id: setup.repository_id,
            pipeline_file_path: ".ferrisgit-ci.yml".to_string(),
            ci_enabled: true,
            required_approvals: 0,
            pipeline_must_succeed: false,
            default_merge_method: Default::default(),
        })),
        Arc::new(FakeSystemSettings::new(system_settings())),
        setup.pipelines.clone(),
        setup.jobs.clone(),
        reader.clone(),
        setup.events.clone(),
        Arc::new(JobExecutionResolver::new(
            setup.execution.clone(),
            setup.execution.clone(),
        )),
        Arc::new(FakeRepositories::new(vec![])),
        Arc::new(FakeUsers::new(vec![])),
        setup.notifications.clone(),
        Arc::new(FakeWebhooks::default()),
        Arc::new(crate::use_cases::fixtures::no_protections()),
    );
    (setup, use_case, reader)
}

async fn run_with(
    use_case: &CreatePipelineUseCase,
    setup: &Setup,
    trigger: PipelineTrigger,
) -> Option<Pipeline> {
    use_case
        .execute(
            setup.repository_id,
            "path",
            "abc123",
            Uuid::new_v4(),
            trigger,
        )
        .await
        .unwrap()
        .into_iter()
        .next()
}

#[tokio::test]
async fn changes_compares_a_moved_branch_with_where_it_was() {
    let (setup, use_case, reader) = setup_with_changed_paths(&["src/main.rs"]);

    run_with(&use_case, &setup, pushed_branch("main")).await;

    assert_eq!(
        reader.compared(),
        vec![("before".to_string(), "abc123".to_string())]
    );
    assert_eq!(job_names(&setup), vec!["always", "build", "deploy"]);
}

#[tokio::test]
async fn changes_compares_a_merge_request_with_the_tip_of_its_target() {
    let (setup, use_case, reader) = setup_with_changed_paths(&["README.md"]);

    run_with(&use_case, &setup, merge_request_trigger()).await;

    assert_eq!(
        reader.compared(),
        vec![("base".to_string(), "abc123".to_string())]
    );
    assert_eq!(job_names(&setup), vec!["always"]);
}

#[tokio::test]
async fn changes_is_met_on_a_new_branch_and_on_a_tag_where_nothing_can_be_compared() {
    for trigger in [
        PipelineTrigger::Branch {
            name: "feature".to_string(),
            previous_sha: None,
        },
        PipelineTrigger::Tag {
            name: "v1".to_string(),
        },
    ] {
        let (setup, use_case, reader) = setup_with_changed_paths(&["README.md"]);

        run_with(&use_case, &setup, trigger).await;

        assert!(reader.compared().is_empty());
        assert_eq!(job_names(&setup), vec!["always", "build", "deploy"]);
    }
}

#[tokio::test]
async fn nothing_is_compared_when_no_job_asks() {
    let setup = setup(Config::with_file(COMPILE_ONLY_YAML));
    let reader = Arc::new(FakeFileReader::new(Some(COMPILE_ONLY_YAML.to_vec())));
    let use_case = CreatePipelineUseCase::new(
        Arc::new(FakeRepositorySettings::new(RepositorySettings {
            repository_id: setup.repository_id,
            pipeline_file_path: ".ferrisgit-ci.yml".to_string(),
            ci_enabled: true,
            required_approvals: 0,
            pipeline_must_succeed: false,
            default_merge_method: Default::default(),
        })),
        Arc::new(FakeSystemSettings::new(system_settings())),
        setup.pipelines.clone(),
        setup.jobs.clone(),
        reader.clone(),
        setup.events.clone(),
        Arc::new(JobExecutionResolver::new(
            setup.execution.clone(),
            setup.execution.clone(),
        )),
        Arc::new(FakeRepositories::new(vec![])),
        Arc::new(FakeUsers::new(vec![])),
        setup.notifications.clone(),
        Arc::new(FakeWebhooks::default()),
        Arc::new(crate::use_cases::fixtures::no_protections()),
    );

    run_with(&use_case, &setup, pushed_branch("main")).await;

    assert!(reader.compared().is_empty());
}

const ZERO: &str = "0000000000000000000000000000000000000000";

const OLD: &str = "1111111111111111111111111111111111111111";

const NEW: &str = "2222222222222222222222222222222222222222";

const COMMIT: &str = "3333333333333333333333333333333333333333";

fn update(old_sha: &str, new_sha: &str, ref_name: &str) -> RefUpdate {
    RefUpdate {
        old_sha: old_sha.to_string(),
        new_sha: new_sha.to_string(),
        ref_name: ref_name.to_string(),
    }
}

fn branch(name: &str, tip_sha: &str) -> BranchInfo {
    BranchInfo {
        name: name.to_string(),
        tip_sha: tip_sha.to_string(),
        is_default: false,
    }
}

fn tag(name: &str, target_sha: &str) -> TagInfo {
    TagInfo {
        name: name.to_string(),
        target_sha: target_sha.to_string(),
        object_sha: target_sha.to_string(),
    }
}

#[test]
fn a_push_asks_for_one_pipeline_per_branch_and_tag() {
    let pushed = pipelines_of_push(
        &[
            update(OLD, NEW, "refs/heads/main"),
            update(ZERO, NEW, "refs/heads/feature/x"),
            update(ZERO, NEW, "refs/tags/v1"),
        ],
        &[branch("main", NEW), branch("feature/x", NEW)],
        // An annotated tag: the command names its object.
        &[TagInfo {
            object_sha: NEW.to_string(),
            ..tag("v1", COMMIT)
        }],
    );

    assert_eq!(
        pushed,
        vec![
            PushedPipeline {
                commit_sha: NEW.to_string(),
                trigger: PipelineTrigger::Branch {
                    name: "main".to_string(),
                    previous_sha: Some(OLD.to_string()),
                },
            },
            PushedPipeline {
                commit_sha: NEW.to_string(),
                trigger: PipelineTrigger::Branch {
                    name: "feature/x".to_string(),
                    previous_sha: None,
                },
            },
            PushedPipeline {
                commit_sha: COMMIT.to_string(),
                trigger: PipelineTrigger::Tag {
                    name: "v1".to_string(),
                },
            },
        ],
        "the tag runs on the commit it peels to, not on the object the command names"
    );
}

#[test]
fn a_tag_somebody_else_moved_since_runs_nothing_for_this_push() {
    let moved = TagInfo {
        object_sha: OLD.to_string(),
        ..tag("v1", COMMIT)
    };
    let pushed = pipelines_of_push(&[update(ZERO, NEW, "refs/tags/v1")], &[], &[moved]);

    assert!(pushed.is_empty(), "{pushed:?}");
}

#[test]
fn deletions_other_refs_and_refused_updates_ask_for_nothing() {
    let pushed = pipelines_of_push(
        &[
            update(OLD, ZERO, "refs/heads/gone"),
            update(OLD, ZERO, "refs/tags/gone"),
            update(ZERO, NEW, "refs/notes/commits"),
            update(OLD, NEW, "refs/heads/refused"),
            update(ZERO, NEW, "refs/tags/refused"),
        ],
        &[branch("refused", OLD), branch("gone", OLD)],
        &[tag("gone", OLD)],
    );

    assert!(pushed.is_empty(), "{pushed:?}");
}

#[tokio::test]
async fn ci_disabled_returns_none_without_touching_anything_else() {
    let setup = setup(Config {
        ci_enabled: false,
        ..Config::with_file(b"stages: []")
    });

    assert!(push(&setup).await.is_none());

    assert!(setup.pipelines.snapshot().is_empty());
    assert!(setup.jobs.snapshot().is_empty());
}

#[tokio::test]
async fn a_commit_with_no_pipeline_file_returns_none() {
    let setup = setup_with_file(None);

    assert!(push(&setup).await.is_none());
}

#[tokio::test]
async fn a_malformed_pipeline_file_still_creates_a_failed_pipeline_carrying_the_parser_message() {
    let setup = setup_with_file(Some(b"not: [valid, yaml".to_vec()));

    let pipeline = push(&setup)
        .await
        .expect("an invalid file must still produce a pipeline the pusher can see");

    assert_eq!(pipeline.status, PipelineStatus::Failed);
    assert_eq!(pipeline.commit_sha, "abc123");
    assert!(
        pipeline
            .error
            .as_deref()
            .unwrap()
            .starts_with("invalid YAML"),
        "the message is the parser's, got {:?}",
        pipeline.error
    );
    let stored = setup.pipelines.snapshot();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].status, PipelineStatus::Failed);
    assert_eq!(stored[0].error, pipeline.error);
    assert!(setup.jobs.snapshot().is_empty(), "no job is created");
    assert!(setup.execution.submitted().is_empty());
}

#[tokio::test]
async fn an_invalid_pipeline_announces_its_failure_and_notifies_the_pusher() {
    let setup = setup_with_file(Some(b"stages: [a]\njobs: {}\nbogus".to_vec()));

    push(&setup).await.unwrap();

    let events = setup.events.pipeline_events();
    assert_eq!(events.len(), 1);
    let (_, PipelineEvent::StatusChanged { status }) = &events[0];
    assert_eq!(*status, PipelineStatus::Failed);
    assert_eq!(setup.notifications.snapshot().len(), 1);
}

#[tokio::test]
async fn each_kind_of_invalid_file_reports_its_own_message() {
    let cases: [(&str, &str); 4] = [
        (
            "stages: [build]\njobs:\n  a:\n    stage: deploy\n    image: alpine\n    script: [\"true\"]\n",
            "stage 'deploy'",
        ),
        (
            "stages: [build]\njobs:\n  a:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    needs: [ghost]\n",
            "ghost",
        ),
        (
            "stages: [build]\njobs:\n  a:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    needs: [b]\n  b:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    needs: [a]\n",
            "a -> b -> a",
        ),
        (
            "stages: [build]\njobs:\n  a:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    cache: [\"Bad Key\"]\n",
            "Bad Key",
        ),
    ];
    for (yaml, expected) in cases {
        let setup = setup_with_file(Some(yaml.as_bytes().to_vec()));

        let pipeline = push(&setup).await.unwrap();

        assert_eq!(pipeline.status, PipelineStatus::Failed, "{expected}");
        assert!(
            pipeline.error.as_deref().unwrap().contains(expected),
            "expected {expected:?} in {:?}",
            pipeline.error
        );
        assert!(setup.jobs.snapshot().is_empty());
    }
}

#[tokio::test]
async fn a_pipeline_file_that_is_not_utf8_is_an_invalid_file_too() {
    let setup = setup_with_file(Some(vec![0xff, 0xfe, 0x00]));

    let pipeline = push(&setup).await.unwrap();

    assert_eq!(pipeline.status, PipelineStatus::Failed);
    assert!(pipeline.error.as_deref().unwrap().contains("UTF-8"));
}

#[tokio::test]
async fn a_missing_pipeline_file_creates_no_pipeline_at_all() {
    let setup = setup_with_file(None);

    assert!(push(&setup).await.is_none());

    assert!(setup.pipelines.snapshot().is_empty());
    assert!(setup.events.pipeline_events().is_empty());
    assert!(setup.notifications.snapshot().is_empty());
}

const MANUAL_ONLY_YAML: &[u8] = b"stages: [deploy]\njobs:\n  release:\n    stage: deploy\n    image: alpine\n    script: [\"true\"]\n    rules: {manual: true}\n";

async fn run_by_hand(setup: &Setup, variables: &[(&str, &str)]) -> Result<Pipeline, DomainError> {
    setup
        .use_case
        .run_by_hand(
            setup.repository_id,
            "path",
            "abc123",
            Uuid::new_v4(),
            pushed_branch("main"),
            None,
            variables
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        )
        .await
}

#[tokio::test]
async fn a_manual_job_waits_to_be_started_and_is_never_submitted_on_its_own() {
    let file = file_with_rules("{manual: true}");
    let setup = setup(Config::with_file(&file));

    let pipeline = push(&setup).await.unwrap();

    let jobs = setup.jobs.snapshot();
    let build = jobs.iter().find(|job| job.name == "build").unwrap();
    assert!(build.manual);
    assert_eq!(build.status, JobStatus::Manual);
    let submitted = setup.execution.submitted();
    assert!(!submitted.contains(&build.id));
    assert_eq!(submitted.len(), 1, "only `always` starts");
    assert_eq!(pipeline.status, PipelineStatus::Pending);
}

#[tokio::test]
async fn a_pipeline_whose_jobs_all_wait_to_be_started_has_already_succeeded() {
    let setup = setup(Config::with_file(MANUAL_ONLY_YAML));

    let pipeline = push(&setup).await.unwrap();

    assert_eq!(pipeline.status, PipelineStatus::Success);
    assert!(setup.execution.submitted().is_empty());
    assert_eq!(setup.jobs.snapshot()[0].status, JobStatus::Manual);
}

#[tokio::test]
async fn a_pipeline_started_by_hand_keeps_its_source_and_variables() {
    let setup = setup(Config::with_file(COMPILE_ONLY_YAML));

    let pipeline = run_by_hand(&setup, &[("GREETING", "hi")]).await.unwrap();

    assert_eq!(pipeline.source, PipelineSource::Web);
    assert_eq!(
        setup.pipelines.variables(pipeline.id).await.unwrap(),
        BTreeMap::from([("GREETING".to_string(), "hi".to_string())])
    );
    assert_eq!(setup.execution.submitted().len(), 1);
}

#[tokio::test]
async fn a_pipeline_started_by_hand_says_why_it_has_nothing_to_run() {
    let off = setup(Config {
        ci_enabled: false,
        ..Config::with_file(COMPILE_ONLY_YAML)
    });
    let no_file = setup_with_file(None);
    let no_job = setup(Config::with_file(
            b"stages: [deploy]\njobs:\n  release:\n    stage: deploy\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n",
        ));
    for (setup, message) in [
        (&off, "CI is turned off"),
        (&no_file, "no pipeline file '.ferrisgit-ci.yml'"),
        (&no_job, "no job for this branch or tag"),
    ] {
        match run_by_hand(setup, &[]).await {
            Err(DomainError::Validation(reason)) => {
                assert!(reason.contains(message), "{reason}")
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
        assert!(setup.pipelines.snapshot().is_empty());
    }
}

#[tokio::test]
async fn a_scheduled_pipeline_keeps_the_jobs_of_its_branch_and_those_for_schedules() {
    let yaml = b"stages: [build]\njobs:\n  everywhere:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n  nightly:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {schedules: true}\n  on-main:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {branches: [main], changes: ['src/**']}\n  on-tags:\n    stage: build\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n";
    let setup = setup(Config::with_file(yaml));
    let schedule_id = Uuid::new_v4();

    let pipeline = setup
        .use_case
        .run_on_schedule(
            setup.repository_id,
            "path",
            "abc123",
            Uuid::new_v4(),
            "main".to_string(),
            None,
            BTreeMap::from([("SUITE".to_string(), "full".to_string())]),
            schedule_id,
        )
        .await
        .unwrap()
        .unwrap();

    assert_eq!(pipeline.source, PipelineSource::Schedule(Some(schedule_id)));
    assert_eq!(
        pipeline.git_ref,
        Some(PipelineRef::Branch("main".to_string()))
    );
    let mut names: Vec<String> = setup
        .jobs
        .snapshot()
        .into_iter()
        .map(|job| job.name)
        .collect();
    names.sort();
    assert_eq!(names, ["everywhere", "nightly", "on-main"]);
    assert_eq!(
        setup.pipelines.variables(pipeline.id).await.unwrap()["SUITE"],
        "full"
    );

    let pushed = setup_with_file(Some(yaml.to_vec()));
    push(&pushed).await.unwrap();
    assert!(
        !pushed
            .jobs
            .snapshot()
            .iter()
            .any(|job| job.name == "nightly"),
        "a job for schedules stays out of a push"
    );
}

#[tokio::test]
async fn a_schedule_whose_branch_keeps_no_job_starts_nothing() {
    let setup = setup(Config::with_file(
            b"stages: [deploy]\njobs:\n  release:\n    stage: deploy\n    image: alpine\n    script: [\"true\"]\n    rules: {tags: ['v*']}\n",
        ));

    let pipeline = setup
        .use_case
        .run_on_schedule(
            setup.repository_id,
            "path",
            "abc123",
            Uuid::new_v4(),
            "main".to_string(),
            None,
            BTreeMap::new(),
            Uuid::new_v4(),
        )
        .await
        .unwrap();

    assert!(pipeline.is_none());
    assert!(setup.pipelines.snapshot().is_empty());
}

#[tokio::test]
async fn only_the_first_stage_is_submitted_at_creation_time() {
    let yaml = b"stages: [build, test, deploy]\njobs:\n  compile:\n    stage: build\n    image: rust:1.82\n    script: [\"cargo build\"]\n  lint:\n    stage: build\n    image: rust:1.82\n    script: [\"cargo clippy\"]\n  unit:\n    stage: test\n    image: rust:1.82\n    script: [\"cargo test\"]\n  ship:\n    stage: deploy\n    image: rust:1.82\n    script: [\"true\"]\n";
    let setup = setup(Config::with_file(yaml));

    push(&setup).await.unwrap();

    let submitted = setup.execution.submitted();
    let names: Vec<String> = setup
        .jobs
        .snapshot()
        .into_iter()
        .filter(|j| submitted.contains(&j.id))
        .map(|j| j.name)
        .collect();
    assert_eq!(
        names,
        vec!["compile", "lint"],
        "later stages wait for the barrier even though they declare no needs"
    );
}

#[tokio::test]
async fn a_valid_pipeline_file_creates_the_pipeline_and_submits_every_job() {
    let setup = setup(Config::with_file(COMPILE_ONLY_YAML));

    let pipeline = push(&setup)
        .await
        .expect("a valid pipeline file must produce a pipeline");

    assert_eq!(pipeline.commit_sha, "abc123");
    assert_eq!(setup.jobs.snapshot().len(), 1);
    assert_eq!(
        setup.execution.submitted().len(),
        1,
        "the created job must be submitted to the execution engine"
    );
    assert!(
        setup
            .events
            .pipeline_events()
            .iter()
            .any(|(_, e)| e.event_type() == "PipelineStatusChanged")
    );
    assert!(
        setup
            .events
            .job_events()
            .iter()
            .any(|(_, e)| e.event_type() == "JobStatusChanged")
    );
}

#[tokio::test]
async fn the_created_pipeline_is_tagged_with_the_currently_active_engine() {
    let setup = setup(Config {
        engine: ExecutionEngine::Kubernetes,
        ..Config::with_file(COMPILE_ONLY_YAML)
    });

    let pipeline = push(&setup).await.unwrap();

    assert_eq!(pipeline.execution_engine, ExecutionEngine::Kubernetes);
}

#[tokio::test]
async fn jobs_are_created_in_stage_order_not_alphabetical_order() {
    // Creation order has to follow `stages`, not the BTreeMap's alphabetical one.
    let yaml = b"stages: [prepare, check]\njobs:\n  a-check:\n    stage: check\n    image: alpine:3.24\n    script: [\"true\"]\n  z-prepare:\n    stage: prepare\n    image: alpine:3.24\n    script: [\"true\"]\n";
    let setup = setup(Config::with_file(yaml));

    push(&setup).await.unwrap();

    let stages: Vec<String> = setup.jobs.snapshot().into_iter().map(|j| j.stage).collect();
    assert_eq!(stages, vec!["prepare", "check"]);
}

#[tokio::test]
async fn a_job_with_unmet_needs_is_not_submitted_at_creation_time() {
    let yaml = b"stages: [build, test]\njobs:\n  compile:\n    stage: build\n    image: rust:1.82\n    script: [\"cargo build\"]\n  unit-tests:\n    stage: test\n    image: rust:1.82\n    script: [\"cargo test\"]\n    needs: [compile]\n";
    let setup = setup(Config::with_file(yaml));

    push(&setup).await.unwrap();

    assert_eq!(
        setup.execution.submitted().len(),
        1,
        "only the needs-less job (compile) should be submitted; unit-tests must wait"
    );
}

#[tokio::test]
async fn a_submission_failure_marks_the_job_failed_instead_of_aborting_pipeline_creation() {
    let setup = setup(Config {
        engine: ExecutionEngine::Kubernetes,
        executor: Some(Arc::new(FailingExecution)),
        ..Config::with_file(COMPILE_ONLY_YAML)
    });

    let _pipeline = push(&setup)
        .await
        .expect("the pipeline row itself must still be created");

    assert_eq!(
        setup.jobs.snapshot()[0].status,
        JobStatus::Failed,
        "a job whose submission fails must end up Failed, not stuck Pending forever"
    );
    assert_eq!(
        setup.pipelines.snapshot()[0].status,
        PipelineStatus::Failed,
        "the pipeline must reach a terminal status too, via the same aggregation ReportJobResultUseCase already does"
    );
    assert_eq!(
        setup.notifications.snapshot().len(),
        1,
        "the submission-failure path must notify the pipeline's pusher exactly once"
    );
}

struct FailingExecution;

#[async_trait]
impl JobExecutionPort for FailingExecution {
    async fn submit(&self, _job: &Job) -> Result<(), DomainError> {
        Err(DomainError::Infrastructure(
            "simulated Kubernetes API failure".to_string(),
        ))
    }
    async fn cancel(&self, _job: &Job) -> Result<(), DomainError> {
        unimplemented!()
    }
}

#[tokio::test]
async fn past_the_most_that_can_wait_a_push_gets_a_failed_pipeline_and_a_person_an_error() {
    let setup = setup_with_file(Some(COMPILE_ONLY_YAML.to_vec()));
    let first = push(&setup).await.unwrap();
    assert_eq!(first.status, PipelineStatus::Pending);
    for _ in 1..MAX_ACTIVE_PIPELINES {
        setup.pipelines.insert(Pipeline {
            id: Uuid::new_v4(),
            ..first.clone()
        });
    }

    let refused = push(&setup).await.unwrap();
    assert_eq!(refused.status, PipelineStatus::Failed);
    assert!(refused.error.unwrap().contains("already waiting"));
    assert!(matches!(
        run_by_hand(&setup, &[]).await,
        Err(DomainError::Conflict(_))
    ));

    setup
        .pipelines
        .update_status(first.id, PipelineStatus::Success)
        .await
        .unwrap();
    assert_eq!(
        push(&setup).await.unwrap().status,
        PipelineStatus::Pending,
        "one ended, so there is room for another"
    );
}
