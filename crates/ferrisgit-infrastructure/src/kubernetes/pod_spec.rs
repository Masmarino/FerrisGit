use crate::kubernetes::cache::pvc_name;
use ferrisgit_domain::job::Job;
use ferrisgit_domain::job_artifacts::JobArtifactsSpec;
use ferrisgit_domain::job_containers::{
    CLONE_IMAGE, DOCKER_DAEMON_IMAGE, DOCKER_DIR, WORKSPACE_DIR, docker_daemon_command,
    docker_job_env, job_shell_script,
};
use k8s_openapi::api::core::v1::{
    Container, EmptyDirVolumeSource, EnvVar, EnvVarSource, ExecAction,
    PersistentVolumeClaimVolumeSource, Pod, PodSecurityContext, PodSpec, Probe,
    ResourceRequirements, SeccompProfile, Secret, SecretKeySelector, SecurityContext, Volume,
    VolumeMount,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use std::collections::BTreeMap;
use uuid::Uuid;

pub const JOB_ID_LABEL: &str = "ferrisgit.io/job-id";
const CACHE_MOUNT_ROOT: &str = "/ferrisgit-cache";

/// The key of the job's Secret that holds its clone token. A CI variable cannot have this name (no `-` in one).
pub const CLONE_TOKEN_KEY: &str = "ferrisgit-clone-token";

/// The container that runs the job's script, whose logs are the job's.
pub const JOB_CONTAINER: &str = "job";
/// The container that clones the repository first; its logs say why when it fails.
pub const CLONE_CONTAINER: &str = "clone";
/// The container that uploads the job's artifacts once its script is over, when it declares some.
pub const ARTIFACTS_CONTAINER: &str = "artifacts";

/// Shared by the job and the artifacts container: a FIFO the job holds open while it runs, and the file its exit status
/// goes to.
const SIGNAL_VOLUME: &str = "signal";
const SIGNAL_DIR: &str = "/ferrisgit-signal";

const WORKSPACE_VOLUME: &str = "workspace";
const DOCKER_VOLUME: &str = "docker";
const DOCKER_DATA_VOLUME: &str = "docker-data";

/// Single place a Pod name is built, so `cancel`'s lookup can't drift from `build_pod`. The job's Secret has the same.
pub fn pod_name(job_id: Uuid) -> String {
    format!("ferrisgit-job-{job_id}")
}

/// What one job may take of the cluster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobPodLimits {
    /// Past it, Kubernetes stops the Pod and the job fails.
    pub time: std::time::Duration,
    /// As Kubernetes writes quantities (`2`, `500m`, `4Gi`), for the job's container and for its Docker daemon. `None`
    /// leaves it to the namespace.
    pub cpu: Option<String>,
    pub memory: Option<String>,
    /// For the workspace, and as much again for what the Docker daemon keeps.
    pub disk: String,
}

impl Default for JobPodLimits {
    fn default() -> Self {
        Self {
            time: std::time::Duration::from_secs(6 * 60 * 60),
            cpu: None,
            memory: None,
            disk: "20Gi".to_string(),
        }
    }
}

impl JobPodLimits {
    fn resources(&self) -> Option<ResourceRequirements> {
        let limits: BTreeMap<String, Quantity> = [("cpu", &self.cpu), ("memory", &self.memory)]
            .into_iter()
            .filter_map(|(name, limit)| Some((name.to_string(), Quantity(limit.clone()?))))
            .collect();
        (!limits.is_empty()).then(|| ResourceRequirements {
            limits: Some(limits),
            ..Default::default()
        })
    }
}

/// Everything a job's Pod is made from.
pub struct PodJob<'a> {
    pub job: &'a Job,
    pub repository_id: Uuid,
    /// Whether its caches are those of the jobs that receive the protected CI variables.
    pub protected: bool,
    pub namespace: &'a str,
    /// Where to clone the repository from, without credentials: the token comes from the Secret.
    pub clone_url: &'a str,
    pub commit_sha: &'a str,
    /// The names of the CI variables, whose values are in the job's Secret.
    pub ci_variable_names: &'a [String],
    pub docker: bool,
    /// Where the artifacts container sends the archive, when the job declares `artifacts`.
    pub artifacts_url: &'a str,
    pub limits: &'a JobPodLimits,
}

fn env(name: &str, value: &str) -> EnvVar {
    EnvVar {
        name: name.to_string(),
        value: Some(value.to_string()),
        ..Default::default()
    }
}

fn env_from_secret(name: &str, secret: &str, key: &str) -> EnvVar {
    EnvVar {
        name: name.to_string(),
        value_from: Some(EnvVarSource {
            secret_key_ref: Some(SecretKeySelector {
                name: secret.to_string(),
                key: key.to_string(),
                optional: Some(false),
            }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn mount(volume: &str, path: &str) -> VolumeMount {
    VolumeMount {
        name: volume.to_string(),
        mount_path: path.to_string(),
        ..Default::default()
    }
}

/// Emptied with the Pod, which Kubernetes stops when it holds more than `size`.
fn empty_dir(name: &str, size: &str) -> Volume {
    Volume {
        name: name.to_string(),
        empty_dir: Some(EmptyDirVolumeSource {
            size_limit: Some(Quantity(size.to_string())),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// For every container but the Docker daemon: a program can't gain more rights than it starts with, so `sudo` doesn't
/// work in a job, which runs as the user of its image, root for most.
fn unprivileged() -> Option<SecurityContext> {
    Some(SecurityContext {
        allow_privilege_escalation: Some(false),
        ..Default::default()
    })
}

/// Holds a socket and a client, or a FIFO and a number.
const SMALL_VOLUME: &str = "256Mi";

/// A name a Secret key and an environment variable can both have.
fn is_secret_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Clones the commit into the workspace, then removes `.git`: the job gets the files, never the token. The token goes in
/// a header rather than the URL, so git never prints it. A merge request pipeline runs on a merge that no branch points
/// to: the clone doesn't have it, so it is fetched by its id.
const CLONE_SCRIPT: &str = r#"set -e
auth="$(printf 'job:%s' "$FERRISGIT_CLONE_TOKEN" | base64 | tr -d '\n')"
git -c http.extraHeader="Authorization: Basic $auth" clone --quiet "$FERRISGIT_CLONE_URL" /workspace
cd /workspace
git cat-file -e "$FERRISGIT_COMMIT^{commit}" 2>/dev/null ||
  git -c http.extraHeader="Authorization: Basic $auth" fetch --quiet origin "$FERRISGIT_COMMIT"
git -c advice.detachedHead=false checkout --quiet "$FERRISGIT_COMMIT"
rm -rf .git"#;

/// After the clone, when the job keeps artifacts: the FIFO, which any user the job's image runs as may open.
const SIGNAL_SETUP: &str = r#"
mkfifo -m 666 /ferrisgit-signal/alive
chmod 777 /ferrisgit-signal"#;

fn clone_container(pod: &PodJob, secret: &str) -> Container {
    let mut script = CLONE_SCRIPT.to_string();
    let mut mounts = vec![mount(WORKSPACE_VOLUME, WORKSPACE_DIR)];
    if pod.job.artifacts.is_some() {
        script.push_str(SIGNAL_SETUP);
        mounts.push(mount(SIGNAL_VOLUME, SIGNAL_DIR));
    }
    Container {
        name: CLONE_CONTAINER.to_string(),
        image: Some(CLONE_IMAGE.to_string()),
        command: Some(vec!["/bin/sh".to_string(), "-c".to_string()]),
        args: Some(vec![script]),
        env: Some(vec![
            env("FERRISGIT_CLONE_URL", pod.clone_url),
            env("FERRISGIT_COMMIT", pod.commit_sha),
            env_from_secret("FERRISGIT_CLONE_TOKEN", secret, CLONE_TOKEN_KEY),
        ]),
        volume_mounts: Some(mounts),
        security_context: unprivileged(),
        ..Default::default()
    }
}

/// The job's script, holding the FIFO open while it runs, and leaving its exit status behind. A job killed before (out
/// of memory) leaves none: the artifacts container counts it as failed.
fn script_with_signal(script: &str) -> String {
    format!(
        "exec 9>{SIGNAL_DIR}/alive\n( {script} )\nstatus=$?\necho \"$status\" > {SIGNAL_DIR}/status\nexit \"$status\""
    )
}

/// Waits for the job's end (the FIFO's other side closes), then, if `when` says so, archives what the paths match and
/// sends it. The paths are expanded like the shell does, one at a time and never evaluated: `artifacts` refuses `$`,
/// quotes and backslashes anyway. `tar` keeps links as links. A failed upload fails the Pod, so the job.
const ARTIFACTS_SCRIPT: &str = r##"cat /ferrisgit-signal/alive > /dev/null
status="$(cat /ferrisgit-signal/status 2>/dev/null)"
[ -n "$status" ] || status=1
case "$FERRISGIT_ARTIFACTS_WHEN" in
  always) ;;
  on_failure) [ "$status" != 0 ] || exit 0 ;;
  *) [ "$status" = 0 ] || exit 0 ;;
esac
cd /workspace || exit 1
set -f
IFS='
'
set --
for pattern in $FERRISGIT_ARTIFACT_PATHS; do
  set +f
  for path in ./$pattern; do
    if [ -e "$path" ] || [ -L "$path" ]; then set -- "$@" "$path"; fi
  done
  set -f
done
if [ "$#" -eq 0 ]; then
  echo "No file matches the artifacts paths: nothing is uploaded."
  exit 0
fi
tar -czf /tmp/artifacts.tar.gz "$@" || { echo "The artifacts could not be archived."; exit 1; }
echo "Uploading the artifacts: $# path(s), $(du -h /tmp/artifacts.tar.gz | cut -f1)."
wget -q -O /dev/null --header "Authorization: Bearer $FERRISGIT_CLONE_TOKEN" --header "Content-Type: application/gzip" --post-file /tmp/artifacts.tar.gz "$FERRISGIT_ARTIFACTS_URL" || { echo "The artifacts could not be uploaded."; exit 1; }"##;

/// Reads the workspace only. It has the job's token, which the job's own container never sees.
fn artifacts_container(pod: &PodJob, spec: &JobArtifactsSpec, secret: &str) -> Container {
    let workspace = VolumeMount {
        read_only: Some(true),
        ..mount(WORKSPACE_VOLUME, WORKSPACE_DIR)
    };
    Container {
        name: ARTIFACTS_CONTAINER.to_string(),
        image: Some(CLONE_IMAGE.to_string()),
        command: Some(vec!["/bin/sh".to_string(), "-c".to_string()]),
        args: Some(vec![ARTIFACTS_SCRIPT.to_string()]),
        env: Some(vec![
            env("FERRISGIT_ARTIFACT_PATHS", &spec.paths.join("\n")),
            env("FERRISGIT_ARTIFACTS_WHEN", spec.when.as_str()),
            env("FERRISGIT_ARTIFACTS_URL", pod.artifacts_url),
            env_from_secret("FERRISGIT_CLONE_TOKEN", secret, CLONE_TOKEN_KEY),
        ]),
        volume_mounts: Some(vec![workspace, mount(SIGNAL_VOLUME, SIGNAL_DIR)]),
        security_context: unprivileged(),
        ..Default::default()
    }
}

/// The Docker daemon, as a native sidecar: it starts before the job, which waits until it answers, and stops with it.
/// It listens on a socket in a volume shared with the job only, never on the network, and copies its client there.
/// Privileged: Docker-in-Docker cannot run otherwise.
fn docker_container(limits: &JobPodLimits) -> Container {
    let socket = format!("unix://{DOCKER_DIR}/docker.sock");
    Container {
        name: "docker".to_string(),
        image: Some(DOCKER_DAEMON_IMAGE.to_string()),
        command: Some(vec!["/bin/sh".to_string(), "-c".to_string()]),
        args: Some(vec![docker_daemon_command()]),
        // No TLS certificates to make: nothing reaches the daemon but through the socket.
        env: Some(vec![env("DOCKER_TLS_CERTDIR", "")]),
        restart_policy: Some("Always".to_string()),
        resources: limits.resources(),
        security_context: Some(SecurityContext {
            privileged: Some(true),
            ..Default::default()
        }),
        startup_probe: Some(Probe {
            exec: Some(ExecAction {
                command: Some(vec![
                    "docker".to_string(),
                    format!("--host={socket}"),
                    "info".to_string(),
                ]),
            }),
            period_seconds: Some(1),
            failure_threshold: Some(120),
            ..Default::default()
        }),
        volume_mounts: Some(vec![
            mount(DOCKER_VOLUME, DOCKER_DIR),
            mount(DOCKER_DATA_VOLUME, "/var/lib/docker"),
        ]),
        ..Default::default()
    }
}

pub fn build_pod(pod: &PodJob) -> Pod {
    let job = pod.job;
    let name = pod_name(job.id);
    let mut labels = BTreeMap::new();
    labels.insert(JOB_ID_LABEL.to_string(), job.id.to_string());

    // The repository's CI variables come from the Secret and win over the file's variables of the same name.
    let ci_names: Vec<&String> = pod
        .ci_variable_names
        .iter()
        .filter(|key| is_secret_env_name(key))
        .collect();
    let mut env_vars: Vec<EnvVar> = job
        .variables
        .iter()
        .filter(|(key, _)| !ci_names.contains(key))
        .map(|(key, value)| env(key, value))
        .collect();
    env_vars.extend(ci_names.iter().map(|key| env_from_secret(key, &name, key)));
    if pod.docker {
        env_vars.extend(
            docker_job_env()
                .iter()
                .map(|(name, value)| env(name, value)),
        );
    }

    let mut volumes = vec![empty_dir(WORKSPACE_VOLUME, &pod.limits.disk)];
    let mut mounts = vec![mount(WORKSPACE_VOLUME, WORKSPACE_DIR)];
    for (i, key) in job.cache.iter().enumerate() {
        volumes.push(Volume {
            name: format!("cache-{i}"),
            persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                claim_name: pvc_name(pod.repository_id, pod.protected, key),
                read_only: Some(false),
            }),
            ..Default::default()
        });
        mounts.push(mount(
            &format!("cache-{i}"),
            &format!("{CACHE_MOUNT_ROOT}/{key}"),
        ));
    }

    let mut init_containers = vec![clone_container(pod, &name)];
    if pod.docker {
        volumes.push(empty_dir(DOCKER_VOLUME, SMALL_VOLUME));
        volumes.push(empty_dir(DOCKER_DATA_VOLUME, &pod.limits.disk));
        mounts.push(mount(DOCKER_VOLUME, DOCKER_DIR));
        init_containers.push(docker_container(pod.limits));
    }
    let mut script = job_shell_script(&job.script, pod.docker);
    if job.artifacts.is_some() {
        volumes.push(empty_dir(SIGNAL_VOLUME, SMALL_VOLUME));
        mounts.push(mount(SIGNAL_VOLUME, SIGNAL_DIR));
        script = script_with_signal(&script);
    }
    let mut containers = vec![Container {
        name: JOB_CONTAINER.to_string(),
        image: job.image.clone(),
        command: Some(vec!["/bin/sh".to_string(), "-c".to_string()]),
        args: Some(vec![script]),
        working_dir: Some(WORKSPACE_DIR.to_string()),
        env: Some(env_vars),
        volume_mounts: Some(mounts),
        resources: pod.limits.resources(),
        security_context: unprivileged(),
        ..Default::default()
    }];
    if let Some(spec) = &job.artifacts {
        containers.push(artifacts_container(pod, spec, &name));
    }

    Pod {
        metadata: ObjectMeta {
            name: Some(name),
            namespace: Some(pod.namespace.to_string()),
            labels: Some(labels),
            ..Default::default()
        },
        spec: Some(PodSpec {
            restart_policy: Some("Never".to_string()),
            init_containers: Some(init_containers),
            containers,
            volumes: Some(volumes),
            // The job's Pod has no business with the Kubernetes API.
            automount_service_account_token: Some(false),
            active_deadline_seconds: i64::try_from(pod.limits.time.as_secs()).ok(),
            security_context: Some(PodSecurityContext {
                seccomp_profile: Some(SeccompProfile {
                    type_: "RuntimeDefault".to_string(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The job's Secret: its clone token and the repository's CI variables. It belongs to the Pod, so Kubernetes deletes it
/// with the Pod.
pub fn build_secret(
    job_id: Uuid,
    namespace: &str,
    pod_uid: &str,
    clone_token: &str,
    ci_variables: &BTreeMap<String, String>,
) -> Secret {
    let mut data: BTreeMap<String, String> = ci_variables
        .iter()
        .filter(|(key, _)| is_secret_env_name(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    data.insert(CLONE_TOKEN_KEY.to_string(), clone_token.to_string());
    let mut labels = BTreeMap::new();
    labels.insert(JOB_ID_LABEL.to_string(), job_id.to_string());
    Secret {
        metadata: ObjectMeta {
            name: Some(pod_name(job_id)),
            namespace: Some(namespace.to_string()),
            labels: Some(labels),
            owner_references: Some(vec![OwnerReference {
                api_version: "v1".to_string(),
                kind: "Pod".to_string(),
                name: pod_name(job_id),
                uid: pod_uid.to_string(),
                ..Default::default()
            }]),
            ..Default::default()
        },
        string_data: Some(data),
        ..Default::default()
    }
}

/// A job's Pod with nothing to clone, for the tests that need a Pod to run and no server to clone from.
#[cfg(test)]
pub(crate) fn pod_without_clone(job: &Job, namespace: &str) -> Pod {
    let mut pod = build_pod(&PodJob {
        job,
        repository_id: Uuid::new_v4(),
        protected: false,
        namespace,
        clone_url: "http://unused.test/none.git",
        commit_sha: "none",
        ci_variable_names: &[],
        docker: false,
        artifacts_url: "",
        limits: &JobPodLimits::default(),
    });
    pod.spec.as_mut().unwrap().init_containers = None;
    pod
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kubernetes::cache::pvc_name;
    use chrono::Utc;
    use ferrisgit_domain::job::JobStatus;
    use std::collections::BTreeMap;

    fn fake_job(cache: Vec<String>) -> Job {
        Job {
            secrets: None,
            id: Uuid::new_v4(),
            pipeline_id: Uuid::new_v4(),
            stage: "build".to_string(),
            name: "compile".to_string(),
            image: Some("rust:1.80".to_string()),
            script: vec!["cargo build".to_string(), "cargo test".to_string()],
            variables: BTreeMap::from([
                ("RUST_LOG".to_string(), "debug".to_string()),
                ("TOKEN".to_string(), "from-the-file".to_string()),
            ]),
            needs: vec![],
            tags: vec![],
            status: JobStatus::Pending,
            runner_id: None,
            logs: String::new(),
            created_at: Utc::now(),
            cache,
            artifacts: None,
            started_at: None,
            finished_at: None,
            manual: false,
            started_by: None,
        }
    }

    const CI_NAMES: [&str; 2] = ["TOKEN", "bad-name"];

    fn pod_of(job: &Job, repository_id: Uuid, docker: bool) -> Pod {
        let names: Vec<String> = CI_NAMES.iter().map(|n| n.to_string()).collect();
        build_pod(&PodJob {
            job,
            repository_id,
            protected: false,
            namespace: "ferrisgit-jobs",
            clone_url: "http://ferrisgit:8080/acme/widget.git",
            commit_sha: "abc123",
            ci_variable_names: &names,
            docker,
            artifacts_url: "http://ferrisgit:8080/api/runner/jobs/x/artifacts",
            limits: &JobPodLimits::default(),
        })
    }

    fn job_container(pod: &Pod) -> &Container {
        &pod.spec.as_ref().unwrap().containers[0]
    }

    fn init_names(pod: &Pod) -> Vec<String> {
        pod.spec
            .as_ref()
            .unwrap()
            .init_containers
            .as_ref()
            .unwrap()
            .iter()
            .map(|c| c.name.clone())
            .collect()
    }

    fn job_with_artifacts() -> Job {
        let mut job = fake_job(vec![]);
        job.artifacts = Some(JobArtifactsSpec {
            paths: vec!["dist/".to_string(), "reports/*.xml".to_string()],
            when: ferrisgit_domain::job_artifacts::ArtifactsWhen::Always,
            expire_in_seconds: 3_600,
        });
        job
    }

    fn value_of<'a>(container: &'a Container, name: &str) -> Option<&'a str> {
        container
            .env
            .as_ref()
            .unwrap()
            .iter()
            .find(|e| e.name == name)
            .and_then(|e| e.value.as_deref())
    }

    #[test]
    fn a_job_with_the_protected_variables_mounts_its_own_caches() {
        let (job, repository_id) = (fake_job(vec!["cargo".to_string()]), Uuid::new_v4());
        let claims = |protected| {
            let pod = build_pod(&PodJob {
                job: &job,
                repository_id,
                protected,
                namespace: "ferrisgit-jobs",
                clone_url: "http://ferrisgit:8080/acme/widget.git",
                commit_sha: "abc123",
                ci_variable_names: &[],
                docker: false,
                artifacts_url: "",
                limits: &JobPodLimits::default(),
            });
            let volumes = pod.spec.unwrap().volumes.unwrap();
            let claims = volumes
                .into_iter()
                .filter_map(|v| v.persistent_volume_claim);
            claims.map(|claim| claim.claim_name).collect::<Vec<_>>()
        };

        assert_eq!(claims(true), [pvc_name(repository_id, true, "cargo")]);
        assert_eq!(claims(false), [pvc_name(repository_id, false, "cargo")]);
        assert_ne!(claims(true), claims(false));
    }

    #[test]
    fn a_job_without_artifacts_has_its_container_alone_and_its_script_as_is() {
        let job = fake_job(vec![]);
        let pod = pod_of(&job, Uuid::new_v4(), false);
        let spec = pod.spec.as_ref().unwrap();
        assert_eq!(spec.containers.len(), 1);
        assert!(
            !spec
                .volumes
                .as_ref()
                .unwrap()
                .iter()
                .any(|v| v.name == SIGNAL_VOLUME)
        );
        assert_eq!(
            job_container(&pod).args.as_ref().unwrap()[0],
            "cargo build && cargo test"
        );
    }

    #[test]
    fn a_job_with_artifacts_signals_its_end_to_a_container_that_uploads_them_with_its_token() {
        let job = job_with_artifacts();
        let pod = pod_of(&job, Uuid::new_v4(), false);
        let spec = pod.spec.as_ref().unwrap();

        let clone = &spec.init_containers.as_ref().unwrap()[0];
        assert!(clone.args.as_ref().unwrap()[0].contains("mkfifo -m 666 /ferrisgit-signal/alive"));

        let script = &job_container(&pod).args.as_ref().unwrap()[0];
        assert!(
            script.starts_with("exec 9>/ferrisgit-signal/alive\n( cargo build && cargo test )\n")
        );
        assert!(script.ends_with("echo \"$status\" > /ferrisgit-signal/status\nexit \"$status\""));
        assert!(
            job_container(&pod)
                .env
                .as_ref()
                .unwrap()
                .iter()
                .all(|e| e.name != "FERRISGIT_CLONE_TOKEN"),
            "the job's script never gets the token"
        );

        let artifacts = &spec.containers[1];
        assert_eq!(artifacts.name, ARTIFACTS_CONTAINER);
        assert_eq!(artifacts.image.as_deref(), Some(CLONE_IMAGE));
        assert_eq!(
            value_of(artifacts, "FERRISGIT_ARTIFACT_PATHS"),
            Some("dist/\nreports/*.xml")
        );
        assert_eq!(
            value_of(artifacts, "FERRISGIT_ARTIFACTS_WHEN"),
            Some("always")
        );
        assert_eq!(
            value_of(artifacts, "FERRISGIT_ARTIFACTS_URL"),
            Some("http://ferrisgit:8080/api/runner/jobs/x/artifacts")
        );
        let token = artifacts
            .env
            .as_ref()
            .unwrap()
            .iter()
            .find(|e| e.name == "FERRISGIT_CLONE_TOKEN")
            .unwrap();
        assert!(token.value.is_none());
        let workspace = artifacts
            .volume_mounts
            .as_ref()
            .unwrap()
            .iter()
            .find(|m| m.mount_path == WORKSPACE_DIR)
            .unwrap();
        assert_eq!(workspace.read_only, Some(true));
    }

    /// A server's repository, with a commit on `main` and the merge of a merge request behind its hidden ref, like
    /// `git_backend` serves it. Returns both commits.
    #[cfg(unix)]
    fn served_repository(bare: &std::path::Path) -> (String, String) {
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .arg("--git-dir")
                .arg(bare)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_string()
        };
        git(&["init", "--quiet", "--bare", "--initial-branch=main"]);
        git(&["config", "uploadpack.hideRefs", "refs/merge-requests"]);
        git(&["config", "uploadpack.allowTipSHA1InWant", "true"]);
        let empty_tree = git(&["hash-object", "-t", "tree", "-w", "/dev/null"]);
        let main = git(&["commit-tree", "-m", "main", &empty_tree]);
        let merge = git(&["commit-tree", "-m", "merge", "-p", &main, &empty_tree]);
        git(&["update-ref", "refs/heads/main", &main]);
        git(&["update-ref", "refs/merge-requests/1/merge", &merge]);
        (main, merge)
    }

    #[cfg(unix)]
    #[test]
    fn the_clone_script_finds_the_commit_of_a_branch_and_the_merge_of_a_merge_request() {
        let root = tempfile::tempdir().unwrap();
        let bare = root.path().join("widget.git");
        let (main, merge) = served_repository(&bare);

        for (name, commit) in [("branch", main), ("merge-request", merge)] {
            let workspace = root.path().join(name);
            // `HEAD` is read before the script removes `.git`.
            let script = CLONE_SCRIPT
                .replace("/workspace", workspace.to_str().unwrap())
                .replace("rm -rf .git", "git rev-parse HEAD; rm -rf .git");
            let output = std::process::Command::new("sh")
                .args(["-c", &script])
                .env("FERRISGIT_CLONE_URL", format!("file://{}", bare.display()))
                .env("FERRISGIT_COMMIT", &commit)
                .env("FERRISGIT_CLONE_TOKEN", "token")
                .output()
                .unwrap();

            assert!(output.status.success(), "{name}: {output:?}");
            assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), commit);
            assert!(!workspace.join(".git").exists());
        }
    }

    /// Runs the artifacts container's script with `sh`, the paths moved to a temporary folder and `wget` replaced by a
    /// copy of what it would send.
    #[cfg(unix)]
    fn run_artifacts_script(
        when: &str,
        job_status: Option<&str>,
    ) -> (std::process::Output, Option<Vec<String>>) {
        use std::process::Command;
        let root = tempfile::tempdir().unwrap();
        let signal = root.path().join("signal");
        let workspace = root.path().join("workspace");
        let bin = root.path().join("bin");
        for folder in [&signal, &workspace, &bin] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for file in [
            "dist/app.js",
            "dist/css/site.css",
            "reports/unit.xml",
            "reports/notes.txt",
            ".env",
            "secret.txt",
        ] {
            let path = workspace.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, file).unwrap();
        }
        std::os::unix::fs::symlink("/etc/hostname", workspace.join("dist/link")).unwrap();
        let sent = root.path().join("sent.tar.gz");
        let wget = bin.join("wget");
        std::fs::write(
            &wget,
            format!(
                "#!/bin/sh\nwhile [ \"$#\" -gt 0 ]; do [ \"$1\" = --post-file ] && cp \"$2\" {}; shift; done\n",
                sent.display()
            ),
        )
        .unwrap();
        Command::new("chmod")
            .arg("755")
            .arg(&wget)
            .status()
            .unwrap();
        assert!(
            Command::new("mkfifo")
                .arg(signal.join("alive"))
                .status()
                .unwrap()
                .success()
        );

        let script = ARTIFACTS_SCRIPT
            .replace(SIGNAL_DIR, signal.to_str().unwrap())
            .replace("/workspace", workspace.to_str().unwrap())
            .replace(
                "/tmp/artifacts.tar.gz",
                root.path().join("out.tar.gz").to_str().unwrap(),
            );
        let child = Command::new("sh")
            .arg("-c")
            .arg(script)
            .env(
                "PATH",
                format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
            )
            .env(
                "FERRISGIT_ARTIFACT_PATHS",
                "dist/\nreports/*.xml\n*\nmissing/*",
            )
            .env("FERRISGIT_ARTIFACTS_WHEN", when)
            .env(
                "FERRISGIT_ARTIFACTS_URL",
                "http://server.test/api/runner/jobs/x/artifacts",
            )
            .env("FERRISGIT_CLONE_TOKEN", "token")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(status) = job_status {
            std::fs::write(signal.join("status"), status).unwrap();
        }
        // The job's side: open, then close.
        drop(
            std::fs::OpenOptions::new()
                .write(true)
                .open(signal.join("alive"))
                .unwrap(),
        );
        let output = child.wait_with_output().unwrap();
        let listed = sent.exists().then(|| {
            let out = Command::new("tar").arg("-tzf").arg(&sent).output().unwrap();
            let mut names: Vec<String> = String::from_utf8(out.stdout)
                .unwrap()
                .lines()
                .map(str::to_string)
                .collect();
            names.sort();
            names
        });
        (output, listed)
    }

    #[cfg(unix)]
    #[test]
    fn the_artifacts_script_sends_what_the_paths_match_when_the_job_ended_as_asked() {
        let (output, listed) = run_artifacts_script("on_success", Some("0\n"));
        assert!(output.status.success());
        let listed = listed.expect("the archive is sent");
        for kept in [
            "./dist/app.js",
            "./dist/css/site.css",
            "./dist/link",
            "./reports/unit.xml",
            "./secret.txt",
        ] {
            assert!(
                listed.iter().any(|name| name == kept),
                "{kept} in {listed:?}"
            );
        }
        // `*` leaves hidden files alone, as the shell does.
        assert!(
            !listed.iter().any(|name| name.ends_with(".env")),
            "{listed:?}"
        );

        let (output, listed) = run_artifacts_script("on_success", Some("1"));
        assert!(output.status.success());
        assert!(listed.is_none(), "a failed job keeps nothing on_success");

        let (_, listed) = run_artifacts_script("on_failure", None);
        assert!(
            listed.is_some(),
            "a job killed before its status counts as failed"
        );
        let (_, listed) = run_artifacts_script("on_failure", Some("0"));
        assert!(listed.is_none());
    }

    #[test]
    fn the_pod_is_labeled_with_the_job_id_runs_in_its_namespace_and_never_restarts() {
        let job = fake_job(vec![]);
        let pod = pod_of(&job, Uuid::new_v4(), false);
        assert_eq!(
            pod.metadata.labels.as_ref().unwrap().get(JOB_ID_LABEL),
            Some(&job.id.to_string())
        );
        assert_eq!(pod.metadata.namespace.as_deref(), Some("ferrisgit-jobs"));
        let spec = pod.spec.as_ref().unwrap();
        assert_eq!(spec.restart_policy.as_deref(), Some("Never"));
        assert_eq!(spec.automount_service_account_token, Some(false));
    }

    #[test]
    fn the_repository_is_cloned_first_into_the_workspace_the_job_runs_from() {
        let job = fake_job(vec![]);
        let pod = pod_of(&job, Uuid::new_v4(), false);

        assert_eq!(init_names(&pod), ["clone"]);
        let clone = &pod.spec.as_ref().unwrap().init_containers.as_ref().unwrap()[0];
        assert_eq!(clone.image.as_deref(), Some(CLONE_IMAGE));
        let env = clone.env.as_ref().unwrap();
        assert!(env.iter().any(|e| e.name == "FERRISGIT_CLONE_URL"
            && e.value.as_deref() == Some("http://ferrisgit:8080/acme/widget.git")));
        assert!(
            env.iter()
                .any(|e| e.name == "FERRISGIT_COMMIT" && e.value.as_deref() == Some("abc123"))
        );
        let token = env
            .iter()
            .find(|e| e.name == "FERRISGIT_CLONE_TOKEN")
            .unwrap();
        assert!(
            token.value.is_none(),
            "the token never sits in the Pod's spec"
        );
        assert_eq!(
            token
                .value_from
                .as_ref()
                .unwrap()
                .secret_key_ref
                .as_ref()
                .unwrap()
                .key,
            CLONE_TOKEN_KEY
        );

        let container = job_container(&pod);
        assert_eq!(container.working_dir.as_deref(), Some("/workspace"));
        assert!(
            container
                .volume_mounts
                .as_ref()
                .unwrap()
                .iter()
                .any(|m| m.mount_path == "/workspace")
        );
    }

    #[test]
    fn the_container_uses_the_jobs_image_and_runs_every_script_line() {
        let job = fake_job(vec![]);
        let pod = pod_of(&job, Uuid::new_v4(), false);
        let container = job_container(&pod);
        assert_eq!(container.image.as_deref(), Some("rust:1.80"));
        assert_eq!(
            container.args.as_ref().unwrap()[0],
            "cargo build && cargo test"
        );
    }

    #[test]
    fn the_ci_variables_come_from_the_secret_and_win_over_the_files_variables() {
        let job = fake_job(vec![]);
        let pod = pod_of(&job, Uuid::new_v4(), false);
        let env = job_container(&pod).env.as_ref().unwrap();

        assert!(
            env.iter()
                .any(|e| e.name == "RUST_LOG" && e.value.as_deref() == Some("debug"))
        );
        let tokens: Vec<&EnvVar> = env.iter().filter(|e| e.name == "TOKEN").collect();
        assert_eq!(tokens.len(), 1);
        assert_eq!(
            tokens[0]
                .value_from
                .as_ref()
                .unwrap()
                .secret_key_ref
                .as_ref()
                .unwrap()
                .name,
            pod_name(job.id)
        );
        assert!(
            !env.iter().any(|e| e.name == "bad-name"),
            "a name no shell can export is left out"
        );
        assert!(
            !env.iter().any(|e| e.name == "FERRISGIT_CLONE_TOKEN"),
            "the job never gets the clone token"
        );
    }

    #[test]
    fn with_docker_a_privileged_daemon_runs_beside_the_job_on_a_shared_socket() {
        let job = fake_job(vec![]);
        let pod = pod_of(&job, Uuid::new_v4(), true);

        assert_eq!(init_names(&pod), ["clone", "docker"]);
        let daemon = &pod.spec.as_ref().unwrap().init_containers.as_ref().unwrap()[1];
        assert_eq!(daemon.image.as_deref(), Some(DOCKER_DAEMON_IMAGE));
        assert_eq!(
            daemon.restart_policy.as_deref(),
            Some("Always"),
            "a native sidecar"
        );
        assert_eq!(
            daemon.security_context.as_ref().unwrap().privileged,
            Some(true)
        );
        assert!(
            daemon.startup_probe.is_some(),
            "the job waits until the daemon answers"
        );

        let container = job_container(&pod);
        assert_eq!(
            container.security_context.as_ref().unwrap().privileged,
            None,
            "the job itself is not privileged"
        );
        assert!(
            container
                .env
                .as_ref()
                .unwrap()
                .iter()
                .any(|e| e.name == "DOCKER_HOST"
                    && e.value.as_deref() == Some("unix:///ferrisgit-docker/docker.sock"))
        );
        assert!(
            container
                .env
                .as_ref()
                .unwrap()
                .iter()
                .any(|e| e.name == "DOCKER_CONFIG"
                    && e.value.as_deref() == Some("/ferrisgit-docker/config")),
            "the client finds buildx and compose"
        );
        assert!(
            container.args.as_ref().unwrap()[0]
                .starts_with("export PATH=\"$PATH:/ferrisgit-docker/bin\"")
        );
        assert!(
            container
                .volume_mounts
                .as_ref()
                .unwrap()
                .iter()
                .any(|m| m.mount_path == DOCKER_DIR)
        );
    }

    #[test]
    fn without_docker_there_is_no_daemon_and_no_privilege() {
        let job = fake_job(vec![]);
        let pod = pod_of(&job, Uuid::new_v4(), false);
        let spec = pod.spec.as_ref().unwrap();
        assert!(
            spec.init_containers
                .as_ref()
                .unwrap()
                .iter()
                .chain(&spec.containers)
                .all(|c| c.security_context.as_ref().unwrap().privileged.is_none())
        );
        assert!(
            !job_container(&pod)
                .env
                .as_ref()
                .unwrap()
                .iter()
                .any(|e| e.name == "DOCKER_HOST")
        );
    }

    #[test]
    fn each_cache_key_mounts_its_own_pvc_at_a_distinct_path() {
        let repository_id = Uuid::new_v4();
        let job = fake_job(vec!["cargo-registry".to_string(), "target-dir".to_string()]);
        let pod = pod_of(&job, repository_id, false);
        let spec = pod.spec.as_ref().unwrap();
        let claim_names: Vec<String> = spec
            .volumes
            .as_ref()
            .unwrap()
            .iter()
            .filter_map(|v| {
                v.persistent_volume_claim
                    .as_ref()
                    .map(|c| c.claim_name.clone())
            })
            .collect();
        assert_eq!(
            claim_names,
            [
                pvc_name(repository_id, false, "cargo-registry"),
                pvc_name(repository_id, false, "target-dir")
            ]
        );
        let paths: Vec<&str> = spec.containers[0]
            .volume_mounts
            .as_ref()
            .unwrap()
            .iter()
            .map(|m| m.mount_path.as_str())
            .filter(|path| path.starts_with(CACHE_MOUNT_ROOT))
            .collect();
        assert_eq!(
            paths,
            [
                "/ferrisgit-cache/cargo-registry",
                "/ferrisgit-cache/target-dir"
            ]
        );
    }

    #[test]
    fn the_secret_holds_the_token_and_the_variables_and_belongs_to_the_pod() {
        let job_id = Uuid::new_v4();
        let variables = BTreeMap::from([
            ("DEPLOY_TOKEN".to_string(), "s3cret".to_string()),
            ("bad name".to_string(), "x".to_string()),
        ]);

        let secret = build_secret(job_id, "ns", "uid-1", "clone-token", &variables);

        let data = secret.string_data.unwrap();
        assert_eq!(data.get("DEPLOY_TOKEN").map(String::as_str), Some("s3cret"));
        assert_eq!(
            data.get(CLONE_TOKEN_KEY).map(String::as_str),
            Some("clone-token")
        );
        assert!(!data.contains_key("bad name"));
        let owner = &secret.metadata.owner_references.unwrap()[0];
        assert_eq!((owner.kind.as_str(), owner.uid.as_str()), ("Pod", "uid-1"));
        assert_eq!(secret.metadata.name, Some(pod_name(job_id)));
    }

    #[test]
    fn a_pod_has_an_end_a_share_of_the_disk_and_no_way_to_more_rights() {
        let job = job_with_artifacts();
        let limits = JobPodLimits {
            cpu: Some("2".to_string()),
            memory: Some("4Gi".to_string()),
            ..Default::default()
        };
        let pod = build_pod(&PodJob {
            job: &job,
            repository_id: Uuid::new_v4(),
            protected: false,
            namespace: "ferrisgit-jobs",
            clone_url: "",
            commit_sha: "",
            ci_variable_names: &[],
            docker: true,
            artifacts_url: "",
            limits: &limits,
        });
        let spec = pod.spec.unwrap();
        assert_eq!(spec.active_deadline_seconds, Some(6 * 60 * 60));
        let profile = spec.security_context.unwrap().seccomp_profile.unwrap();
        assert_eq!(profile.type_, "RuntimeDefault");
        for volume in spec.volumes.unwrap() {
            assert!(
                volume.empty_dir.unwrap().size_limit.is_some(),
                "{}",
                volume.name
            );
        }
        let containers = spec.init_containers.unwrap().into_iter();
        for container in containers.chain(spec.containers) {
            let security = container.security_context.unwrap();
            if container.name == "docker" {
                assert_eq!(security.privileged, Some(true));
            } else {
                assert_eq!(security.allow_privilege_escalation, Some(false));
            }
            if [JOB_CONTAINER, "docker"].contains(&container.name.as_str()) {
                let limits = container.resources.unwrap().limits.unwrap();
                assert_eq!(limits["memory"].0, "4Gi");
                assert_eq!(limits["cpu"].0, "2");
            }
        }
    }
}
