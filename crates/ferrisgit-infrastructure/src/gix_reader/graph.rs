use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::{
    BranchGraph, BranchLane, CommitInfo, GitReadError, GixRepositoryReader, GraphCommit,
    commit_info, newest_first_walk, open, walked_commit,
};

/// Commits of the default branch the graph gives.
const TRUNK_LIMIT: usize = 40;

/// Commits of the default branch looked at to find where the others leave it.
const SEARCH_WINDOW: usize = 2000;

const BRANCH_LIMIT: usize = 12;

const BRANCH_COMMIT_LIMIT: usize = 20;

impl GixRepositoryReader {
    /// The recent history of the default branch, the branches merged into it over that time, then the branches with
    /// commits it does not have, latest first. `None` when the repository has no commit.
    pub fn branch_graph(&self, disk_path: &Path) -> Result<Option<BranchGraph>, GitReadError> {
        let branches = self.list_branches(disk_path)?;
        let Some(default) = branches.iter().find(|branch| branch.is_default) else {
            return Ok(None);
        };
        let mut tags: HashMap<String, Vec<String>> = HashMap::new();
        for tag in self.list_tags(disk_path)? {
            tags.entry(tag.target_sha).or_default().push(tag.name);
        }

        let repo = open(disk_path)?;
        let head = commit(&repo, parse(&default.tip_sha)?)?;
        let head_id = head.id;
        let mut trunk_ids = HashSet::new();
        let mut trunk = Vec::new();
        let mut merges = Vec::new();
        let mut next = Some(head);
        while let Some(current) = next.take().filter(|_| trunk_ids.len() < SEARCH_WINDOW) {
            trunk_ids.insert(current.id);
            let mut parents = current.parent_ids().map(|id| id.detach());
            let first_parent = parents.next();
            if trunk.len() < TRUNK_LIMIT {
                if let Some(merged_tip) = parents.next() {
                    merges.push((current.id, merged_tip));
                }
                let info = commit_info(&current)?;
                trunk.push(GraphCommit {
                    tags: tags.remove(&info.sha).unwrap_or_default(),
                    commit: info,
                });
            }
            // A shallow repository ends where its history was cut.
            next = first_parent.and_then(|id| commit(&repo, id).ok());
        }
        let reachable = newest_first_walk(&repo, [head_id])?
            .take(SEARCH_WINDOW)
            .map(|info| Ok(walked_commit(info)?.id))
            .collect::<Result<HashSet<_>, GitReadError>>()?;

        let mut lanes = Vec::new();
        for (merge, tip) in merges.into_iter().take(BRANCH_LIMIT) {
            let (commits, fork_sha) = own_commits(&repo, tip, &trunk_ids)?;
            if !commits.is_empty() {
                let tip_sha = tip.to_string();
                lanes.push(BranchLane {
                    name: branches
                        .iter()
                        .find(|branch| branch.tip_sha == tip_sha)
                        .map(|branch| branch.name.clone()),
                    commits,
                    fork_sha,
                    merge_sha: Some(merge.to_string()),
                });
            }
        }

        let mut open_lanes = Vec::new();
        for branch in branches.iter().filter(|branch| !branch.is_default) {
            let tip = parse(&branch.tip_sha)?;
            // A branch can name a commit the default branch already has: nothing of its own to show.
            if !reachable.contains(&tip) && !trunk_ids.contains(&tip) {
                let committed_at = commit_info(&commit(&repo, tip)?)?.committed_at;
                open_lanes.push((committed_at, tip, branch.name.clone()));
            }
        }
        open_lanes.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
        let open_branch_count = open_lanes.len();
        let known: HashSet<_> = trunk_ids.union(&reachable).copied().collect();
        for (_, tip, name) in open_lanes.into_iter().take(BRANCH_LIMIT) {
            let (commits, fork_sha) = own_commits(&repo, tip, &known)?;
            lanes.push(BranchLane {
                name: Some(name),
                commits,
                fork_sha,
                merge_sha: None,
            });
        }

        Ok(Some(BranchGraph {
            default_branch: default.name.clone(),
            commits: trunk,
            branches: lanes,
            open_branch_count,
        }))
    }
}

/// The commits from `tip` down to the first one of `known`, newest first, and that one. It is `None` when it is too
/// far, or when the branch started on its own.
fn own_commits(
    repo: &gix::Repository,
    tip: gix::ObjectId,
    known: &HashSet<gix::ObjectId>,
) -> Result<(Vec<CommitInfo>, Option<String>), GitReadError> {
    let mut commits = Vec::new();
    let mut next = Some(tip);
    while let Some(id) = next.take() {
        if known.contains(&id) {
            return Ok((commits, Some(id.to_string())));
        }
        if commits.len() == BRANCH_COMMIT_LIMIT {
            break;
        }
        let Ok(current) = commit(repo, id) else { break };
        commits.push(commit_info(&current)?);
        next = current.parent_ids().next().map(|id| id.detach());
    }
    Ok((commits, None))
}

fn parse(sha: &str) -> Result<gix::ObjectId, GitReadError> {
    gix::ObjectId::from_hex(sha.as_bytes()).map_err(GitReadError::other)
}

fn commit(repo: &gix::Repository, id: gix::ObjectId) -> Result<gix::Commit<'_>, GitReadError> {
    repo.find_object(id)
        .map_err(GitReadError::other)?
        .try_into_commit()
        .map_err(GitReadError::other)
}
