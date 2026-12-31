use crate::kubernetes::live_log::{LogFollower, job_is_running};
use crate::kubernetes::pod_spec::{
    ARTIFACTS_CONTAINER, CLONE_CONTAINER, JOB_CONTAINER, JOB_ID_LABEL,
};
use ferrisgit_application::use_cases::job_environment::{JobEnvironmentSource, mask_values};
use ferrisgit_application::use_cases::report_job_result::ReportJobResultUseCase;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::job::{JobStatus, JobStorePort, MAX_LOG_BYTES};
use ferrisgit_domain::job_reports::mask_job_tokens;
use ferrisgit_domain::notification::NotificationStorePort;
use ferrisgit_domain::pipeline::PipelineStorePort;
use ferrisgit_domain::repository::RepositoryStorePort;
use ferrisgit_domain::user::UserRepositoryPort;
use ferrisgit_domain::webhook_dispatcher::WebhookDispatcherPort;
use futures::{AsyncReadExt, StreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::api::{Api, DeleteParams, LogParams};
use kube::runtime::{WatchStreamExt, watcher};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::task::JoinHandle;
use uuid::Uuid;

pub struct PodWatcher {
    client: kube::Client,
    namespace: String,
    report: Arc<ReportJobResultUseCase>,
    jobs: Arc<dyn JobStorePort>,
    pipelines: Arc<dyn PipelineStorePort>,
    repositories: Arc<dyn RepositoryStorePort>,
    users: Arc<dyn UserRepositoryPort>,
    notifications: Arc<dyn NotificationStorePort>,
    webhooks: Arc<dyn WebhookDispatcherPort>,
    environments: Arc<dyn JobEnvironmentSource>,
    /// The jobs whose log is followed while they run.
    followed: Mutex<HashMap<Uuid, JoinHandle<()>>>,
}

impl PodWatcher {
    #[expect(clippy::too_many_arguments)]
    pub fn new(
        client: kube::Client,
        namespace: String,
        report: Arc<ReportJobResultUseCase>,
        jobs: Arc<dyn JobStorePort>,
        pipelines: Arc<dyn PipelineStorePort>,
        repositories: Arc<dyn RepositoryStorePort>,
        users: Arc<dyn UserRepositoryPort>,
        notifications: Arc<dyn NotificationStorePort>,
        webhooks: Arc<dyn WebhookDispatcherPort>,
        environments: Arc<dyn JobEnvironmentSource>,
    ) -> Self {
        Self {
            client,
            namespace,
            report,
            jobs,
            pipelines,
            repositories,
            users,
            notifications,
            webhooks,
            environments,
            followed: Mutex::default(),
        }
    }

    pub async fn run(&self) {
        let pods: Api<Pod> = Api::namespaced(self.client.clone(), &self.namespace);
        let config = watcher::Config::default().labels(JOB_ID_LABEL);
        let mut stream = watcher(pods.clone(), config)
            .default_backoff()
            .applied_objects()
            .boxed();
        while let Some(event) = stream.next().await {
            match event {
                Ok(pod) => {
                    if let Err(err) = self.handle_pod(&pods, pod).await {
                        tracing::error!(error = %err, "failed to process a watched Kubernetes Pod event");
                    }
                }
                Err(err) => tracing::error!(error = %err, "Kubernetes watch stream error"),
            }
        }
    }

    async fn handle_pod(&self, pods: &Api<Pod>, pod: Pod) -> Result<(), DomainError> {
        let Some(job_id) = pod
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(JOB_ID_LABEL))
            .and_then(|v| Uuid::parse_str(v).ok())
        else {
            return Ok(());
        };
        let name = pod.metadata.name.clone().unwrap_or_default();
        let Some(phase) = terminal_phase(&pod) else {
            if job_is_running(&pod) {
                self.follow_log(pods, name, job_id);
            }
            return Ok(());
        };
        let followed = self.followed.lock().unwrap().remove(&job_id);
        if let Some(followed) = followed {
            followed.abort();
            let _ = followed.await;
        }
        let job = self.jobs.find_without_logs(job_id).await.ok().flatten();
        let pipeline_id = job.as_ref().map(|j| j.pipeline_id);

        let (mut logs, complete) = self.logs_of(pods, &name, job_id).await;
        // Kubernetes does not mask anything: the values of the masked CI variables, and the job's token, are hidden here,
        // before storing. The token first: a masked value found inside it would keep it from being recognised.
        let masked = match &job {
            Some(job) => match self.environments.environment(job).await {
                Ok(environment) => environment.masked_values,
                Err(err) => {
                    tracing::warn!(error = %err, job_id = %job_id, "could not read the values to mask; the job's logs are not stored");
                    return Err(err);
                }
            },
            None => vec![],
        };
        logs.retain(|log| !log.is_empty());
        if !logs.is_empty() {
            let logs = tokio::task::spawn_blocking(move || {
                let masked = logs.iter().map(|log| masked_log(log, &masked));
                masked.collect::<String>()
            })
            .await
            .map_err(crate::error::infra)?;
            // Instead of the lines that were followed. When some of it couldn't be read, they may have more.
            if complete {
                self.jobs.replace_logs(job_id, &logs).await?;
            } else {
                self.jobs.append_logs_at(job_id, 0, &logs).await?;
            }
        }

        let status = if phase == "Succeeded" {
            JobStatus::Success
        } else {
            JobStatus::Failed
        };
        let triggered_by = self.report.execute(job_id, status).await?;
        if let Some(pipeline_id) = pipeline_id {
            ferrisgit_application::use_cases::report_job_result::notify_pipeline_failure(
                triggered_by,
                pipeline_id,
                &self.pipelines,
                &self.repositories,
                &self.users,
                &self.notifications,
                &self.webhooks,
            )
            .await;
        }

        if let Err(err) = pods.delete(&name, &DeleteParams::default()).await {
            tracing::warn!(error = %err, job_id = %job_id, pod = %name, "failed to delete a terminal Pod; it may be left behind in the cluster");
        }
        Ok(())
    }

    fn follow_log(&self, pods: &Api<Pod>, pod: String, job_id: Uuid) {
        let mut followed = self.followed.lock().unwrap();
        // Those of canceled jobs too, whose Pod was deleted before it was over.
        followed.retain(|_, task| !task.is_finished());
        followed.entry(job_id).or_insert_with(|| {
            let follower = LogFollower {
                pods: pods.clone(),
                jobs: self.jobs.clone(),
                environments: self.environments.clone(),
            };
            tokio::spawn(async move { follower.follow(&pod, job_id).await })
        });
    }

    /// The clone's logs (empty unless it failed), then the job's, and whether they could all be read.
    async fn logs_of(&self, pods: &Api<Pod>, name: &str, job_id: Uuid) -> (Vec<Vec<u8>>, bool) {
        let mut logs = Vec::new();
        let mut complete = true;
        for container in [CLONE_CONTAINER, JOB_CONTAINER, ARTIFACTS_CONTAINER] {
            match container_log(pods, name, container).await {
                Ok(log) => logs.extend(log),
                Err(err) => {
                    complete = false;
                    tracing::warn!(error = %err, job_id = %job_id, pod = %name, container, "failed to fetch logs from a terminal Pod; the job's logs may be incomplete")
                }
            }
        }
        (logs, complete)
    }
}

/// What a container printed so far, as bytes: the limit can cut a character in two. `None` for one that never ran.
pub(super) async fn container_log(
    pods: &Api<Pod>,
    pod: &str,
    container: &str,
) -> Result<Option<Vec<u8>>, kube::Error> {
    let params = LogParams {
        container: Some(container.to_string()),
        limit_bytes: Some(MAX_LOG_BYTES as i64),
        ..Default::default()
    };
    let stream = match pods.log_stream(pod, &params).await {
        Err(kube::Error::Api(err)) if err.code == 400 => return Ok(None),
        stream => stream?,
    };
    let mut log = Vec::new();
    let mut stream = std::pin::pin!(stream);
    stream
        .read_to_end(&mut log)
        .await
        .map_err(kube::Error::ReadEvents)?;
    Ok(Some(log))
}

/// `log` as text, without the job's token, the masked values, nor the NUL that PostgreSQL refuses.
pub(super) fn hide_secrets(log: &[u8], masked: &[String]) -> String {
    let text = String::from_utf8_lossy(log).replace('\0', "");
    mask_values(&mask_job_tokens(&text), masked)
}

/// What a container printed, without the job's token nor the masked values. When it was too long to be read whole, its end
/// goes too: a value cut in two isn't recognised.
pub(super) fn masked_log(log: &[u8], masked: &[String]) -> String {
    let mut text = hide_secrets(log, masked);
    if log.len() >= MAX_LOG_BYTES {
        let longest = masked.iter().map(String::len).max().unwrap_or(0).max(256);
        let kept = text.len().saturating_sub(longest);
        text.truncate(text.floor_char_boundary(kept));
        text.push_str("\n[This log is too long: what comes next is not kept.]\n");
    }
    text
}

/// `Succeeded` or `Failed` once the Pod is over. A job container that could not even start never opened the FIFO the
/// artifacts container waits on, so that Pod would run forever: it counts as failed.
fn terminal_phase(pod: &Pod) -> Option<&'static str> {
    let status = pod.status.as_ref()?;
    match status.phase.as_deref() {
        Some("Succeeded") => return Some("Succeeded"),
        Some("Failed") => return Some("Failed"),
        _ => {}
    }
    let statuses = status.container_statuses.as_deref().unwrap_or_default();
    let has_artifacts = statuses.iter().any(|c| c.name == ARTIFACTS_CONTAINER);
    let job_never_started = statuses.iter().any(|c| {
        c.name == JOB_CONTAINER
            && c.state
                .as_ref()
                .and_then(|state| state.terminated.as_ref())
                .is_some_and(|terminated| {
                    matches!(
                        terminated.reason.as_deref(),
                        Some("StartError" | "ContainerCannotRun")
                    )
                })
    });
    (has_artifacts && job_never_started).then_some("Failed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kubernetes::job_execution_test_doubles::*;
    use crate::kubernetes::pod_spec::{pod_name, pod_without_clone};
    use crate::kubernetes::test_support::{TestNamespace, test_client};
    use async_trait::async_trait;
    use chrono::Utc;
    use ferrisgit_application::job_execution_resolver::JobExecutionResolver;
    use ferrisgit_domain::job::Job;
    use ferrisgit_domain::job_execution::JobExecutionPort;
    use ferrisgit_domain::pipeline::{Pipeline, PipelineStatus};
    use ferrisgit_domain::settings::ExecutionEngine;
    use ferrisgit_domain::webhook_event::WebhookEvent;
    use std::time::Duration;
    use tokio::time::{sleep, timeout};

    /// Never called here (single-job pipelines, `list_runnable` returns nothing), it just satisfies the constructor.
    #[derive(Default)]
    struct NoopExecution;
    #[async_trait]
    impl JobExecutionPort for NoopExecution {
        async fn submit(&self, _job: &Job) -> Result<(), DomainError> {
            Ok(())
        }
        async fn cancel(&self, _job: &Job) -> Result<(), DomainError> {
            Ok(())
        }
    }

    fn job_execution_resolver() -> Arc<JobExecutionResolver> {
        let noop = Arc::new(NoopExecution);
        Arc::new(JobExecutionResolver::new(noop.clone(), noop))
    }

    fn job(script: Vec<String>) -> Job {
        Job {
            script,
            ..running_job()
        }
    }

    fn pipeline_for(the_job: &Job) -> Pipeline {
        Pipeline {
            workflow: Default::default(),
            id: the_job.pipeline_id,
            repository_id: Uuid::new_v4(),
            commit_sha: "abc".to_string(),
            status: PipelineStatus::Running,
            execution_engine: ExecutionEngine::Kubernetes,
            triggered_by: Uuid::new_v4(),
            created_at: Utc::now(),
            finished_at: None,
            error: None,
            merge_request: None,
            git_ref: None,
            rerun_of: None,
            source: Default::default(),
        }
    }

    struct FakeRepositories(ferrisgit_domain::repository::Repository);
    #[async_trait]
    impl ferrisgit_domain::repository::RepositoryStorePort for FakeRepositories {
        async fn create(
            &self,
            _new_repo: ferrisgit_domain::repository::NewRepository,
            _disk_path: String,
        ) -> Result<ferrisgit_domain::repository::Repository, DomainError> {
            unimplemented!()
        }
        async fn list_for_owner(
            &self,
            _owner_id: Uuid,
        ) -> Result<Vec<ferrisgit_domain::repository::Repository>, DomainError> {
            unimplemented!()
        }
        async fn find_by_owner_and_name(
            &self,
            _owner_id: Uuid,
            _name: &str,
        ) -> Result<Option<ferrisgit_domain::repository::Repository>, DomainError> {
            unimplemented!()
        }
        async fn find_by_group_and_name(
            &self,
            _group_id: Uuid,
            _name: &str,
        ) -> Result<Option<ferrisgit_domain::repository::Repository>, DomainError> {
            unimplemented!()
        }
        async fn find_by_id(
            &self,
            _id: Uuid,
        ) -> Result<Option<ferrisgit_domain::repository::Repository>, DomainError> {
            Ok(Some(self.0.clone()))
        }
        async fn list_for_group(
            &self,
            _group_id: Uuid,
        ) -> Result<Vec<ferrisgit_domain::repository::Repository>, DomainError> {
            unimplemented!()
        }
    }

    struct FakeUsers(ferrisgit_domain::user::User);
    #[async_trait]
    impl ferrisgit_domain::user::UserRepositoryPort for FakeUsers {
        async fn find_by_username(
            &self,
            _username: &str,
        ) -> Result<Option<ferrisgit_domain::user::User>, DomainError> {
            unimplemented!()
        }
        async fn find_by_id(
            &self,
            _id: Uuid,
        ) -> Result<Option<ferrisgit_domain::user::User>, DomainError> {
            Ok(Some(self.0.clone()))
        }
        async fn create(
            &self,
            _new_user: ferrisgit_domain::user::NewUser,
        ) -> Result<ferrisgit_domain::user::User, DomainError> {
            unimplemented!()
        }
        async fn count(&self) -> Result<i64, DomainError> {
            unimplemented!()
        }
        async fn update_email(
            &self,
            _user_id: Uuid,
            _email: String,
        ) -> Result<ferrisgit_domain::user::User, DomainError> {
            unimplemented!()
        }
        async fn update_password_hash(
            &self,
            _user_id: Uuid,
            _password_hash: String,
        ) -> Result<(), DomainError> {
            unimplemented!()
        }
        async fn count_admins(&self) -> Result<i64, DomainError> {
            unimplemented!()
        }
        async fn set_admin(&self, _user_id: Uuid, _is_admin: bool) -> Result<(), DomainError> {
            unimplemented!()
        }
        async fn delete(
            &self,
            _user_id: Uuid,
            _heir_id: Uuid,
        ) -> Result<Vec<ferrisgit_domain::repository::Repository>, DomainError> {
            unimplemented!()
        }
        async fn search(
            &self,
            _query: &str,
            _limit: i64,
        ) -> Result<Vec<ferrisgit_domain::user::User>, DomainError> {
            unimplemented!()
        }
        async fn find_by_username_ignore_case(
            &self,
            _username: &str,
        ) -> Result<Option<ferrisgit_domain::user::User>, DomainError> {
            Ok(None)
        }
        async fn find_by_email_ignore_case(
            &self,
            _email: &str,
        ) -> Result<Option<ferrisgit_domain::user::User>, DomainError> {
            Ok(None)
        }
    }

    struct FakeNotifications;
    #[async_trait]
    impl ferrisgit_domain::notification::NotificationStorePort for FakeNotifications {
        async fn create(
            &self,
            _notification: ferrisgit_domain::notification::NewNotification,
        ) -> Result<(), DomainError> {
            Ok(())
        }
        async fn list_for_recipient(
            &self,
            _recipient_id: Uuid,
            _limit: i64,
        ) -> Result<Vec<ferrisgit_domain::notification::Notification>, DomainError> {
            unimplemented!()
        }
        async fn unread_count(&self, _recipient_id: Uuid) -> Result<i64, DomainError> {
            unimplemented!()
        }
        async fn mark_read(
            &self,
            _notification_id: Uuid,
            _recipient_id: Uuid,
        ) -> Result<(), DomainError> {
            unimplemented!()
        }
        async fn mark_all_read(&self, _recipient_id: Uuid) -> Result<(), DomainError> {
            unimplemented!()
        }
    }

    struct FakeWebhooks;
    #[async_trait]
    impl WebhookDispatcherPort for FakeWebhooks {
        async fn dispatch(
            &self,
            _repository_id: Uuid,
            _event: WebhookEvent,
        ) -> Result<(), DomainError> {
            Ok(())
        }
    }

    fn repository(id: Uuid) -> ferrisgit_domain::repository::Repository {
        ferrisgit_domain::repository::Repository {
            id,
            owner_id: Uuid::new_v4(),
            name: "hello".to_string(),
            group_id: None,
            description: String::new(),
            disk_path: "hello.git".to_string(),
            visibility: ferrisgit_domain::repository::RepositoryVisibility::Private,
            created_at: Utc::now(),
        }
    }

    fn user(id: Uuid) -> ferrisgit_domain::user::User {
        ferrisgit_domain::user::User {
            id,
            username: "florian".to_string(),
            email: "florian@example.com".to_string(),
            password_hash: "hash".to_string(),
            is_admin: false,
            created_at: Utc::now(),
        }
    }

    fn pod_with(phase: &str, job_reason: Option<&str>, artifacts: bool) -> Pod {
        use k8s_openapi::api::core::v1::{
            ContainerState, ContainerStateTerminated, ContainerStatus, PodStatus,
        };
        let container = |name: &str, reason: Option<&str>| ContainerStatus {
            name: name.to_string(),
            state: Some(ContainerState {
                terminated: reason.map(|reason| ContainerStateTerminated {
                    reason: Some(reason.to_string()),
                    exit_code: 128,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut statuses = vec![container(JOB_CONTAINER, job_reason)];
        if artifacts {
            statuses.push(container(ARTIFACTS_CONTAINER, None));
        }
        Pod {
            status: Some(PodStatus {
                phase: Some(phase.to_string()),
                container_statuses: Some(statuses),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_pod_is_over_when_kubernetes_says_so_or_its_job_could_not_start_beside_the_artifacts_container()
     {
        assert_eq!(
            terminal_phase(&pod_with("Succeeded", None, true)),
            Some("Succeeded")
        );
        assert_eq!(
            terminal_phase(&pod_with("Failed", None, false)),
            Some("Failed")
        );
        assert_eq!(terminal_phase(&pod_with("Running", None, true)), None);
        assert_eq!(
            terminal_phase(&pod_with("Running", Some("Completed"), true)),
            None,
            "the upload may still run"
        );
        assert_eq!(
            terminal_phase(&pod_with("Running", Some("StartError"), true)),
            Some("Failed")
        );
        assert_eq!(
            terminal_phase(&pod_with("Running", Some("StartError"), false)),
            None
        );
    }

    async fn wait_for_terminal_phase(pods: &Api<Pod>, name: &str) -> Pod {
        timeout(Duration::from_secs(60), async {
            loop {
                let pod = pods.get(name).await.unwrap();
                if let Some(phase) = pod.status.as_ref().and_then(|s| s.phase.as_deref())
                    && (phase == "Succeeded" || phase == "Failed")
                {
                    return pod;
                }
                sleep(Duration::from_millis(500)).await;
            }
        })
        .await
        .expect("pod did not reach a terminal phase in time")
    }

    #[test]
    fn a_log_cut_at_its_limit_shows_no_part_of_a_masked_value() {
        let masked = ["super-secret".to_string()];
        assert_eq!(
            masked_log(b"a super-secret \xff", &masked),
            "a *** \u{fffd}"
        );

        let mut log = vec![b'x'; MAX_LOG_BYTES - 5];
        log.extend(b"super");
        let text = masked_log(&log, &masked);
        assert!(!text.contains("xs"), "a part of the value is left");
        assert!(text.ends_with("what comes next is not kept.]\n"));
    }

    #[tokio::test]
    async fn handle_pod_reports_success_captures_logs_and_deletes_a_succeeded_pod() {
        let client = test_client().await;
        let ns = TestNamespace::create(&client).await;
        let the_job = job(vec!["echo hello-from-the-job".to_string()]);
        let jobs = Arc::new(FakeJobs::default());
        jobs.0.lock().unwrap().push(the_job.clone());
        let pipelines = Arc::new(FakePipelines(pipeline_for(&the_job)));
        let events = Arc::new(FakeEvents::default());
        let report = Arc::new(ReportJobResultUseCase::new(
            jobs.clone(),
            pipelines.clone(),
            events,
            job_execution_resolver(),
        ));
        let watcher = PodWatcher::new(
            client.clone(),
            ns.name.clone(),
            report,
            jobs.clone(),
            pipelines.clone(),
            Arc::new(FakeRepositories(repository(Uuid::new_v4()))),
            Arc::new(FakeUsers(user(Uuid::new_v4()))),
            Arc::new(FakeNotifications),
            Arc::new(FakeWebhooks),
            Arc::new(FakeEnvironments::default()),
        );

        let pod = pod_without_clone(&the_job, &ns.name);
        let pods: Api<Pod> = Api::namespaced(client, &ns.name);
        pods.create(&kube::api::PostParams::default(), &pod)
            .await
            .unwrap();
        let terminal_pod = wait_for_terminal_phase(&pods, &pod_name(the_job.id)).await;

        watcher.handle_pod(&pods, terminal_pod).await.unwrap();

        assert_eq!(jobs.0.lock().unwrap()[0].status, JobStatus::Success);
        assert!(
            jobs.0.lock().unwrap()[0]
                .logs
                .contains("hello-from-the-job")
        );
        assert!(
            pods.get(&pod_name(the_job.id)).await.is_err(),
            "pod should have been deleted"
        );
    }

    #[tokio::test]
    async fn handle_pod_reports_failure_for_a_failed_pod() {
        let client = test_client().await;
        let ns = TestNamespace::create(&client).await;
        let the_job = job(vec!["exit 1".to_string()]);
        let jobs = Arc::new(FakeJobs::default());
        jobs.0.lock().unwrap().push(the_job.clone());
        let pipelines = Arc::new(FakePipelines(pipeline_for(&the_job)));
        let report = Arc::new(ReportJobResultUseCase::new(
            jobs.clone(),
            pipelines.clone(),
            Arc::new(FakeEvents::default()),
            job_execution_resolver(),
        ));
        let watcher = PodWatcher::new(
            client.clone(),
            ns.name.clone(),
            report,
            jobs.clone(),
            pipelines.clone(),
            Arc::new(FakeRepositories(repository(Uuid::new_v4()))),
            Arc::new(FakeUsers(user(Uuid::new_v4()))),
            Arc::new(FakeNotifications),
            Arc::new(FakeWebhooks),
            Arc::new(FakeEnvironments::default()),
        );

        let pod = pod_without_clone(&the_job, &ns.name);
        let pods: Api<Pod> = Api::namespaced(client, &ns.name);
        pods.create(&kube::api::PostParams::default(), &pod)
            .await
            .unwrap();
        let terminal_pod = wait_for_terminal_phase(&pods, &pod_name(the_job.id)).await;

        watcher.handle_pod(&pods, terminal_pod).await.unwrap();

        assert_eq!(jobs.0.lock().unwrap()[0].status, JobStatus::Failed);
    }

    #[tokio::test]
    async fn a_pod_still_pending_or_running_is_left_alone() {
        let client = test_client().await;
        let ns = TestNamespace::create(&client).await;
        let the_job = job(vec!["sleep 30".to_string()]);
        let jobs = Arc::new(FakeJobs::default());
        jobs.0.lock().unwrap().push(the_job.clone());
        let pipelines = Arc::new(FakePipelines(pipeline_for(&the_job)));
        let report = Arc::new(ReportJobResultUseCase::new(
            jobs.clone(),
            pipelines.clone(),
            Arc::new(FakeEvents::default()),
            job_execution_resolver(),
        ));
        let watcher = PodWatcher::new(
            client.clone(),
            ns.name.clone(),
            report,
            jobs.clone(),
            pipelines.clone(),
            Arc::new(FakeRepositories(repository(Uuid::new_v4()))),
            Arc::new(FakeUsers(user(Uuid::new_v4()))),
            Arc::new(FakeNotifications),
            Arc::new(FakeWebhooks),
            Arc::new(FakeEnvironments::default()),
        );

        let pod = pod_without_clone(&the_job, &ns.name);
        let pods: Api<Pod> = Api::namespaced(client, &ns.name);
        pods.create(&kube::api::PostParams::default(), &pod)
            .await
            .unwrap();
        let name = pod_name(the_job.id);
        sleep(Duration::from_secs(3)).await;
        let live_pod = pods.get(&name).await.unwrap();

        watcher.handle_pod(&pods, live_pod).await.unwrap();

        assert_eq!(
            jobs.0.lock().unwrap()[0].status,
            JobStatus::Running,
            "must not be touched while the pod is still running"
        );
        assert!(
            pods.get(&name).await.is_ok(),
            "must not delete a pod that hasn't finished"
        );
        pods.delete(&name, &DeleteParams::default()).await.ok();
    }

    #[tokio::test]
    async fn run_drives_a_real_pod_to_a_reported_terminal_status_through_the_actual_watch_stream() {
        let client = test_client().await;
        let ns = TestNamespace::create(&client).await;
        let the_job = job(vec!["echo first; sleep 8; echo last".to_string()]);
        let jobs = Arc::new(FakeJobs::default());
        jobs.0.lock().unwrap().push(the_job.clone());
        let pipelines = Arc::new(FakePipelines(pipeline_for(&the_job)));
        let report = Arc::new(ReportJobResultUseCase::new(
            jobs.clone(),
            pipelines.clone(),
            Arc::new(FakeEvents::default()),
            job_execution_resolver(),
        ));
        let watcher = Arc::new(PodWatcher::new(
            client.clone(),
            ns.name.clone(),
            report,
            jobs.clone(),
            pipelines.clone(),
            Arc::new(FakeRepositories(repository(Uuid::new_v4()))),
            Arc::new(FakeUsers(user(Uuid::new_v4()))),
            Arc::new(FakeNotifications),
            Arc::new(FakeWebhooks),
            Arc::new(FakeEnvironments::default()),
        ));
        let watcher_handle = tokio::spawn({
            let watcher = watcher.clone();
            async move {
                watcher.run().await;
            }
        });

        let pod = pod_without_clone(&the_job, &ns.name);
        let pods: Api<Pod> = Api::namespaced(client, &ns.name);
        pods.create(&kube::api::PostParams::default(), &pod)
            .await
            .unwrap();

        // The last line may be stored a moment before the Pod is reported over, so only what is shown first counts.
        let mut first_shown = String::new();
        let reported = timeout(Duration::from_secs(60), async {
            loop {
                {
                    let job = &jobs.0.lock().unwrap()[0];
                    if job.status == JobStatus::Success {
                        return;
                    }
                    if first_shown.is_empty() {
                        first_shown.clone_from(&job.logs);
                    }
                }
                sleep(Duration::from_millis(500)).await;
            }
        })
        .await;

        watcher_handle.abort();
        reported.expect("the watch loop should have reported the job Success within the timeout");
        assert_eq!(first_shown, "first\n", "shown before the job's end");
        assert_eq!(jobs.0.lock().unwrap()[0].logs, "first\nlast\n");
    }
}
