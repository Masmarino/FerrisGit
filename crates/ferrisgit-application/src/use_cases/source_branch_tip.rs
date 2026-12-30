use ferrisgit_domain::branch::BranchReaderPort;
use ferrisgit_domain::error::DomainError;

/// Where the source branch points now. Reviews and approvals are tied to this commit.
pub(crate) async fn source_branch_tip(
    branch_reader: &dyn BranchReaderPort,
    repository_disk_path: &str,
    source_branch: &str,
) -> Result<String, DomainError> {
    branch_reader
        .list_branches(repository_disk_path)
        .await?
        .into_iter()
        .find(|branch| branch.name == source_branch)
        .map(|branch| branch.tip_sha)
        .ok_or_else(|| DomainError::Validation("source branch no longer exists".to_string()))
}

/// `Conflict` when the source branch is no longer at the commit the caller read.
pub(crate) fn check_still_at(tip_sha: &str, read_sha: Option<&str>) -> Result<(), DomainError> {
    match read_sha {
        Some(read) if read != tip_sha => Err(DomainError::Conflict(
            "commits were pushed to this merge request since you read it: review them first"
                .to_string(),
        )),
        _ => Ok(()),
    }
}
