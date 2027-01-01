use std::sync::Arc;

use chrono::{DateTime, Utc};
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::finding::{FindingStorePort, ScanTarget, ScannedCommit};
use ferrisgit_domain::merge_request::MergeRequestStorePort;
use ferrisgit_domain::pipeline::{Pipeline, PipelineRef, PipelineStorePort};
use ferrisgit_domain::sarif;
use uuid::Uuid;

/// How many times over a pipeline may have been run again for its first run to be looked for.
const MAX_RERUNS: usize = 100;

/// Records the findings of a SARIF report a job attached.
pub struct RecordFindingsUseCase {
    pub pipelines: Arc<dyn PipelineStorePort>,
    pub merge_requests: Arc<dyn MergeRequestStorePort>,
    pub findings: Arc<dyn FindingStorePort>,
}

impl RecordFindingsUseCase {
    pub async fn execute(
        &self,
        pipeline: &Pipeline,
        job_id: Uuid,
        report_name: &str,
        content: &[u8],
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        // A report of another shape was accepted as SARIF all the same: it can be downloaded, it only gives no finding.
        let analyses = sarif::analyses(content).unwrap_or_else(|reason| {
            tracing::warn!(pipeline_id = %pipeline.id, %job_id, "no finding read from a SARIF report: {reason}");
            Vec::new()
        });
        let target = match (&pipeline.merge_request, &pipeline.git_ref) {
            (Some(run), _) => {
                let id = run.merge_request_id;
                match self.merge_requests.find_by_id(id).await? {
                    Some(mr) => ScanTarget::MergeRequest {
                        id,
                        target_branch: mr.target_branch,
                    },
                    None => ScanTarget::Nothing,
                }
            }
            (None, Some(PipelineRef::Branch(branch))) => ScanTarget::Branch(branch.clone()),
            (None, Some(PipelineRef::Tag(_)) | None) => ScanTarget::Nothing,
        };
        let commit = ScannedCommit {
            repository_id: pipeline.repository_id,
            pipeline_id: pipeline.id,
            job_id,
            name: report_name.to_string(),
            target,
            commit_sha: pipeline.commit_sha.clone(),
            commit_at: self.first_run_at(pipeline).await?,
            pipeline_at: pipeline.created_at,
        };
        self.findings.record(&commit, &analyses, now).await
    }

    /// When the pipeline this one runs again started: running an old commit again doesn't make it the last one.
    async fn first_run_at(&self, pipeline: &Pipeline) -> Result<DateTime<Utc>, DomainError> {
        let mut at = pipeline.created_at;
        let mut rerun_of = pipeline.rerun_of;
        for _ in 0..MAX_RERUNS {
            let Some(id) = rerun_of else { break };
            let Some(earlier) = self.pipelines.find_by_id(id).await? else {
                break;
            };
            at = earlier.created_at;
            rerun_of = earlier.rerun_of;
        }
        Ok(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeFindings, FakeMergeRequests, FakePipelines};
    use crate::use_cases::fixtures;
    use chrono::Duration;
    use ferrisgit_domain::pipeline::{MergeRequestPipeline, PipelineStatus};

    const EMPTY: &[u8] = br#"{"version":"2.1.0","runs":[]}"#;

    async fn recorded(pipelines: Vec<Pipeline>, content: &[u8]) -> ScannedCommit {
        let pipeline = pipelines[0].clone();
        let mut mr = fixtures::merge_request(pipeline.repository_id, Uuid::new_v4());
        mr.target_branch = "release".to_string();
        if let Some(run) = &pipeline.merge_request {
            mr.id = run.merge_request_id;
        }
        let findings = Arc::new(FakeFindings::default());
        let use_case = RecordFindingsUseCase {
            pipelines: Arc::new(FakePipelines::new(pipelines)),
            merge_requests: Arc::new(FakeMergeRequests::new(vec![mr])),
            findings: findings.clone(),
        };
        use_case
            .execute(&pipeline, Uuid::new_v4(), "sarif", content, Utc::now())
            .await
            .unwrap();
        let (commit, analyses) = findings.recorded.lock().unwrap().pop().unwrap();
        assert_eq!(analyses, 0);
        commit
    }

    fn pipeline() -> Pipeline {
        fixtures::pipeline(Uuid::new_v4(), PipelineStatus::Running)
    }

    #[tokio::test]
    async fn a_commit_is_compared_with_its_branch_or_the_target_of_its_merge_request() {
        let mut on_branch = pipeline();
        on_branch.git_ref = Some(PipelineRef::Branch("main".to_string()));
        let commit = recorded(vec![on_branch], EMPTY).await;
        assert_eq!(commit.target, ScanTarget::Branch("main".to_string()));

        let mut on_tag = pipeline();
        on_tag.git_ref = Some(PipelineRef::Tag("v1".to_string()));
        assert_eq!(
            recorded(vec![on_tag], EMPTY).await.target,
            ScanTarget::Nothing
        );

        let id = Uuid::new_v4();
        let mut on_merge_request = pipeline();
        on_merge_request.merge_request = Some(MergeRequestPipeline {
            merge_request_id: id,
            source_sha: "def".to_string(),
        });
        let target_branch = "release".to_string();
        assert_eq!(
            recorded(vec![on_merge_request], EMPTY).await.target,
            ScanTarget::MergeRequest { id, target_branch }
        );
    }

    #[tokio::test]
    async fn a_pipeline_run_again_is_as_old_as_its_first_run() {
        let mut first = pipeline();
        first.created_at = Utc::now() - Duration::days(3);
        let mut second = pipeline();
        second.rerun_of = Some(first.id);
        let mut third = pipeline();
        third.rerun_of = Some(second.id);
        let at = (first.created_at, third.created_at);
        let commit = recorded(vec![third, second, first], EMPTY).await;
        assert_eq!((commit.commit_at, commit.pipeline_at), at);
    }

    #[tokio::test]
    async fn a_report_of_another_shape_gives_no_finding() {
        recorded(vec![pipeline()], br#"{"version":"2.1.0","runs":[{}]}"#).await;
    }
}
