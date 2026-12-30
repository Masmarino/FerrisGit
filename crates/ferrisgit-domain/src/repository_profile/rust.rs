use super::text::{is_inside, is_plain_version, toml_has_table, toml_string};
use super::{DetectedProject, ProjectKind, Tree};

/// A crate inside a workspace is part of it, not a project of its own.
pub(super) fn rust_projects(tree: &Tree) -> Vec<DetectedProject> {
    let mut projects: Vec<DetectedProject> = Vec::new();
    for dir in tree.dirs_with("Cargo.toml") {
        if projects.iter().any(|root| is_inside(&dir, &root.dir)) {
            continue;
        }
        let manifest = tree.read(&dir, "Cargo.toml").unwrap_or_default();
        let toolchain = tree
            .read(&dir, "rust-toolchain.toml")
            .and_then(|text| toml_string(text, "channel"))
            .or_else(|| {
                tree.read(&dir, "rust-toolchain")
                    .map(|text| text.trim().to_string())
                    .filter(|text| !text.is_empty() && !text.contains('['))
            })
            .or_else(|| toml_string(manifest, "rust-version"))
            // Only a plain version becomes an image tag (rust:1.98.1). A channel such as `nightly`, or anything else
            // found in the repository, is never copied into the proposed pipeline.
            .filter(|version| is_plain_version(version));
        projects.push(DetectedProject {
            evidence: tree.evidence(
                &dir,
                &["Cargo.toml", "rust-toolchain.toml", "rust-toolchain"],
            ),
            kind: ProjectKind::Rust {
                workspace: toml_has_table(manifest, "workspace"),
                toolchain,
                sqlx_offline: tree.has_folder_inside(&dir, ".sqlx"),
                sqlx_postgres: tree.declares_sqlx_postgres(&dir),
            },
            dir,
        });
    }
    projects
}
