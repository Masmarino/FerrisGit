use ferrisgit_domain::branch::BranchInfo;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::issue::IssueStatus;
use ferrisgit_domain::protected_branch::RefUpdate;
use ferrisgit_domain::repository::Repository;
use ferrisgit_domain::text_references::closed_issues;
use uuid::Uuid;

use crate::routes::issues::close_issue;
use crate::routes::repositories::read_git;
use crate::state::AppState;

/// Past this many commits reaching the default branch at once, the older ones close nothing.
const MAX_COMMITS: usize = 250;

/// Past this many issues, the others stay open: each one notifies its author and calls the webhooks.
const MAX_ISSUES: usize = 50;

pub(crate) async fn default_branch(
    state: &AppState,
    repo: &Repository,
) -> Result<Option<BranchInfo>, DomainError> {
    let branches = state.branch_reader.list_branches(&repo.disk_path).await?;
    Ok(branches.into_iter().find(|branch| branch.is_default))
}

/// Closes what the commits a push brought to the default branch say they close. Not those of its first push: the
/// numbers in the history of a repository that is brought here are those of another tracker.
pub(crate) async fn close_after_push(
    state: &AppState,
    repo: &Repository,
    actor: Uuid,
    updates: &[RefUpdate],
) {
    let closing = async {
        let Some(branch) = default_branch(state, repo).await? else {
            return Ok(());
        };
        let name = format!("refs/heads/{}", branch.name);
        match updates.iter().find(|update| update.ref_name == name) {
            Some(update) if !update.is_creation() => {
                let (old, new) = (update.old_sha.clone(), branch.tip_sha);
                close_from_commits(state, repo, actor, old, new, Vec::new()).await
            }
            _ => Ok(()),
        }
    };
    if let Err(err) = closing.await {
        tracing::error!(error = %err, repository_id = %repo.id, "failed to close the issues named in a push");
    }
}

/// Closes what the commits between `old` and `new`, and `texts`, say they close. An issue that is already closed or that
/// doesn't exist is left alone.
pub(crate) async fn close_from_commits(
    state: &AppState,
    repo: &Repository,
    actor: Uuid,
    old: String,
    new: String,
    mut texts: Vec<String>,
) -> Result<(), DomainError> {
    texts.extend(
        read_git(state, &repo.disk_path, move |git, path| {
            git.messages_between(path, &old, &new, MAX_COMMITS)
        })
        .await?,
    );
    let mut numbers: Vec<i32> = texts.iter().flat_map(|text| closed_issues(text)).collect();
    numbers.sort_unstable();
    numbers.dedup();
    for number in numbers.into_iter().take(MAX_ISSUES) {
        if let Some(issue) = state.issues.find_by_number(repo.id, number).await?
            && issue.status != IssueStatus::Done
        {
            close_issue(state).execute(issue.id, actor).await?;
        }
    }
    Ok(())
}
