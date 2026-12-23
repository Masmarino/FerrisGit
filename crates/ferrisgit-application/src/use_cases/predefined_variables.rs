use std::collections::BTreeMap;

use ferrisgit_domain::job::Job;
use ferrisgit_domain::merge_request::MergeRequest;
use ferrisgit_domain::pipeline::{Pipeline, PipelineRef};
use ferrisgit_domain::repository::Repository;

const SHORT_SHA_LENGTH: usize = 8;

/// What the predefined variables of a job are read from.
pub struct JobContext<'a> {
    pub job: &'a Job,
    pub pipeline: &'a Pipeline,
    pub repository: &'a Repository,
    /// `owner/name`, or `group/subgroup/name`.
    pub repository_path: &'a str,
    /// The merge request a merge request pipeline is about.
    pub merge_request: Option<&'a MergeRequest>,
    /// Whether the job receives the protected CI variables.
    pub protected: bool,
    /// Where people reach the server.
    pub public_url: &'a str,
}

/// The variables every job gets about what it runs for. The names are GitLab's where they mean the same thing, so that a
/// script written for one works on the other. One that doesn't apply (the tag of a branch pipeline) is absent, not empty.
pub fn predefined_variables(context: &JobContext<'_>) -> BTreeMap<String, String> {
    let JobContext {
        job,
        pipeline,
        repository,
        repository_path,
        merge_request,
        protected,
        public_url,
    } = context;
    let server_url = public_url.trim_end_matches('/');
    let project_url = format!("{server_url}/repositories/{repository_path}");
    let pipeline_url = format!("{project_url}/-/pipelines/{}", pipeline.id);
    let namespace = repository_path
        .rsplit_once('/')
        .map_or("", |(namespace, _)| namespace);

    let mut variables: BTreeMap<&str, String> = BTreeMap::from([
        ("CI", "true".to_string()),
        ("FERRISGIT_CI", "true".to_string()),
        ("CI_SERVER_URL", server_url.to_string()),
        ("CI_PROJECT_ID", repository.id.to_string()),
        ("CI_PROJECT_NAME", repository.name.clone()),
        ("CI_PROJECT_NAMESPACE", namespace.to_string()),
        ("CI_PROJECT_PATH", repository_path.to_string()),
        ("CI_PIPELINE_ID", pipeline.id.to_string()),
        ("CI_PIPELINE_SOURCE", pipeline.source.as_str().to_string()),
        ("CI_COMMIT_SHA", pipeline.commit_sha.clone()),
        (
            "CI_COMMIT_SHORT_SHA",
            pipeline.commit_sha.chars().take(SHORT_SHA_LENGTH).collect(),
        ),
        ("CI_COMMIT_REF_PROTECTED", protected.to_string()),
        ("CI_JOB_ID", job.id.to_string()),
        ("CI_JOB_NAME", job.name.clone()),
        ("CI_JOB_STAGE", job.stage.clone()),
        ("CI_JOB_URL", format!("{pipeline_url}/jobs/{}", job.id)),
        ("CI_PIPELINE_URL", pipeline_url),
        ("CI_PROJECT_URL", project_url),
    ]);

    if let Some(image) = &job.image {
        variables.insert("CI_JOB_IMAGE", image.clone());
    }
    match &pipeline.git_ref {
        Some(PipelineRef::Branch(name)) => {
            variables.insert("CI_COMMIT_REF_NAME", name.clone());
            variables.insert("CI_COMMIT_BRANCH", name.clone());
        }
        Some(PipelineRef::Tag(name)) => {
            variables.insert("CI_COMMIT_REF_NAME", name.clone());
            variables.insert("CI_COMMIT_TAG", name.clone());
        }
        None => {}
    }
    if job.manual {
        variables.insert("CI_JOB_MANUAL", "true".to_string());
    }
    if let Some(run) = &pipeline.merge_request {
        variables.insert("CI_MERGE_REQUEST_ID", run.merge_request_id.to_string());
        variables.insert("CI_MERGE_REQUEST_SOURCE_BRANCH_SHA", run.source_sha.clone());
    }
    if let Some(mr) = merge_request {
        variables.insert("CI_COMMIT_REF_NAME", mr.source_branch.clone());
        variables.insert("CI_MERGE_REQUEST_TITLE", mr.title.clone());
        variables.insert(
            "CI_MERGE_REQUEST_SOURCE_BRANCH_NAME",
            mr.source_branch.clone(),
        );
        variables.insert(
            "CI_MERGE_REQUEST_TARGET_BRANCH_NAME",
            mr.target_branch.clone(),
        );
    }
    variables
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::use_cases::fixtures::{job, merge_request, pipeline, repository};
    use ferrisgit_domain::job::JobStatus;
    use ferrisgit_domain::pipeline::{MergeRequestPipeline, PipelineSource, PipelineStatus};
    use uuid::Uuid;

    const SHA: &str = "9fceb02d0ae598e95dc970b74767f19372d61af8";

    fn variables(
        pipeline: &Pipeline,
        merge_request: Option<&MergeRequest>,
    ) -> BTreeMap<String, String> {
        let repository = Repository {
            name: "widget".to_string(),
            ..repository(Uuid::new_v4())
        };
        predefined_variables(&JobContext {
            job: &job(pipeline.id, JobStatus::Pending),
            pipeline,
            repository: &repository,
            repository_path: "acme/team/widget",
            merge_request,
            protected: false,
            public_url: "https://git.example.com/",
        })
    }

    fn pipeline_of(git_ref: Option<PipelineRef>) -> Pipeline {
        Pipeline {
            commit_sha: SHA.to_string(),
            git_ref,
            ..pipeline(Uuid::new_v4(), PipelineStatus::Pending)
        }
    }

    #[test]
    fn a_branch_pipeline_names_its_commit_branch_and_pages() {
        let pipeline = pipeline_of(Some(PipelineRef::Branch("feature/x".to_string())));
        let vars = variables(&pipeline, None);

        let page = format!(
            "https://git.example.com/repositories/acme/team/widget/-/pipelines/{}",
            pipeline.id
        );
        for (name, value) in [
            ("CI", "true"),
            ("FERRISGIT_CI", "true"),
            ("CI_SERVER_URL", "https://git.example.com"),
            ("CI_PROJECT_NAME", "widget"),
            ("CI_PROJECT_NAMESPACE", "acme/team"),
            ("CI_PROJECT_PATH", "acme/team/widget"),
            ("CI_COMMIT_SHA", SHA),
            ("CI_COMMIT_SHORT_SHA", "9fceb02d"),
            ("CI_COMMIT_REF_NAME", "feature/x"),
            ("CI_COMMIT_BRANCH", "feature/x"),
            ("CI_COMMIT_REF_PROTECTED", "false"),
            ("CI_PIPELINE_SOURCE", "push"),
            ("CI_PIPELINE_URL", page.as_str()),
            ("CI_JOB_NAME", "compile"),
            ("CI_JOB_STAGE", "build"),
            ("CI_JOB_IMAGE", "rust"),
        ] {
            assert_eq!(vars.get(name).map(String::as_str), Some(value), "{name}");
        }
        assert_eq!(
            vars["CI_JOB_URL"],
            format!("{page}/jobs/{}", vars["CI_JOB_ID"])
        );
        assert!(!vars.contains_key("CI_COMMIT_TAG"));
        assert!(!vars.contains_key("CI_JOB_MANUAL"));
        assert!(!vars.keys().any(|name| name.starts_with("CI_MERGE_REQUEST")));
    }

    #[test]
    fn a_pipeline_started_by_hand_says_so_and_so_does_a_manual_job() {
        let pipeline = Pipeline {
            source: PipelineSource::Web,
            ..pipeline_of(Some(PipelineRef::Branch("main".to_string())))
        };
        let repository = repository(Uuid::new_v4());
        let job = Job {
            manual: true,
            ..job(pipeline.id, JobStatus::Pending)
        };
        let vars = predefined_variables(&JobContext {
            job: &job,
            pipeline: &pipeline,
            repository: &repository,
            repository_path: "acme/widget",
            merge_request: None,
            protected: false,
            public_url: "https://git.example.com",
        });

        assert_eq!(vars["CI_PIPELINE_SOURCE"], "web");
        assert_eq!(vars["CI_JOB_MANUAL"], "true");
    }

    #[test]
    fn a_tag_pipeline_has_a_tag_and_no_branch() {
        let vars = variables(
            &pipeline_of(Some(PipelineRef::Tag("v1.0".to_string()))),
            None,
        );

        assert_eq!(vars["CI_COMMIT_TAG"], "v1.0");
        assert_eq!(vars["CI_COMMIT_REF_NAME"], "v1.0");
        assert!(!vars.contains_key("CI_COMMIT_BRANCH"));
    }

    #[test]
    fn a_merge_request_pipeline_names_both_branches_and_the_source_commit() {
        let mr = merge_request(Uuid::new_v4(), Uuid::new_v4());
        let pipeline = Pipeline {
            merge_request: Some(MergeRequestPipeline {
                merge_request_id: mr.id,
                source_sha: "abc123".to_string(),
            }),
            source: PipelineSource::MergeRequest,
            ..pipeline_of(None)
        };
        let vars = variables(&pipeline, Some(&mr));

        assert_eq!(vars["CI_PIPELINE_SOURCE"], "merge_request_event");
        assert_eq!(vars["CI_COMMIT_SHA"], SHA);
        assert_eq!(vars["CI_MERGE_REQUEST_ID"], mr.id.to_string());
        assert_eq!(vars["CI_MERGE_REQUEST_TITLE"], mr.title);
        assert_eq!(vars["CI_MERGE_REQUEST_SOURCE_BRANCH_SHA"], "abc123");
        assert_eq!(
            vars["CI_MERGE_REQUEST_SOURCE_BRANCH_NAME"],
            mr.source_branch
        );
        assert_eq!(
            vars["CI_MERGE_REQUEST_TARGET_BRANCH_NAME"],
            mr.target_branch
        );
        assert_eq!(vars["CI_COMMIT_REF_NAME"], mr.source_branch);
        assert!(!vars.contains_key("CI_COMMIT_BRANCH"));
    }
}
