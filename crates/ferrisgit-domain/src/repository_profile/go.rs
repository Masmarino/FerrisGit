use super::text::{join, major_minor};
use super::{DetectedProject, ProjectKind, Tree};

pub(super) fn go_projects(tree: &Tree) -> Vec<DetectedProject> {
    tree.dirs_with("go.mod")
        .into_iter()
        .map(|dir| {
            let go_version = tree.read(&dir, "go.mod").and_then(|text| {
                text.lines().find_map(|line| {
                    line.trim()
                        .strip_prefix("go ")
                        .map(str::trim)
                        .and_then(major_minor)
                })
            });
            DetectedProject {
                evidence: vec![join(&dir, "go.mod")],
                kind: ProjectKind::Go { go_version },
                dir,
            }
        })
        .collect()
}
