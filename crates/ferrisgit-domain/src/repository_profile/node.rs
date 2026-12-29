use std::collections::{BTreeMap, BTreeSet};

use super::text::{is_inside, major_version};
use super::{DetectedProject, NodeFramework, PackageManager, ProjectKind, TestRunner, Tree};

/// A package of a workspace (`packages/*`) is built by the workspace's root.
pub(super) fn node_projects(tree: &Tree) -> Vec<DetectedProject> {
    let mut projects = Vec::new();
    let mut workspaces: Vec<String> = Vec::new();
    for dir in tree.dirs_with("package.json") {
        if workspaces.iter().any(|root| is_inside(&dir, root)) {
            continue;
        }
        let Some(manifest) = tree
            .read(&dir, "package.json")
            .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        else {
            continue;
        };
        let dependencies: BTreeSet<&str> = ["dependencies", "devDependencies"]
            .iter()
            .filter_map(|key| manifest.get(*key).and_then(|deps| deps.as_object()))
            .flat_map(|deps| deps.keys().map(String::as_str))
            .collect();
        let node_version = tree
            .read(&dir, ".nvmrc")
            .or_else(|| tree.read(&dir, ".node-version"))
            .and_then(major_version)
            .or_else(|| {
                manifest
                    .pointer("/engines/node")
                    .and_then(|value| value.as_str())
                    .and_then(major_version)
            });
        projects.push(DetectedProject {
            evidence: tree.evidence(
                &dir,
                &[
                    "package.json",
                    "package-lock.json",
                    "pnpm-lock.yaml",
                    "yarn.lock",
                    "bun.lockb",
                    "bun.lock",
                    ".nvmrc",
                    ".node-version",
                    "angular.json",
                ],
            ),
            kind: ProjectKind::Node {
                package_manager: package_manager(tree, &dir, &manifest),
                node_version,
                scripts: scripts(&manifest),
                framework: framework(tree.has(&dir, "angular.json"), &dependencies),
                test_runner: test_runner(&dependencies),
            },
            dir: dir.clone(),
        });
        if manifest.get("workspaces").is_some() || tree.has(&dir, "pnpm-workspace.yaml") {
            workspaces.push(dir);
        }
    }
    projects
}

/// Found from the lockfile, or else from the `packageManager` field of the manifest. npm when neither says.
fn package_manager(tree: &Tree, dir: &str, manifest: &serde_json::Value) -> PackageManager {
    let declared = manifest
        .get("packageManager")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if tree.has(dir, "pnpm-lock.yaml") || declared.starts_with("pnpm@") {
        PackageManager::Pnpm
    } else if tree.has(dir, "bun.lockb")
        || tree.has(dir, "bun.lock")
        || declared.starts_with("bun@")
    {
        PackageManager::Bun
    } else if tree.has(dir, "yarn.lock") || declared.starts_with("yarn@") {
        // Yarn 2 and later declare themselves, or leave a .yarnrc.yml; a bare yarn.lock is Yarn 1's.
        if declared.starts_with("yarn@1") || (declared.is_empty() && !tree.has(dir, ".yarnrc.yml"))
        {
            PackageManager::YarnClassic
        } else {
            PackageManager::Yarn
        }
    } else {
        PackageManager::Npm
    }
}

fn scripts(manifest: &serde_json::Value) -> BTreeMap<String, String> {
    manifest
        .get("scripts")
        .and_then(|scripts| scripts.as_object())
        .map(|scripts| {
            scripts
                .iter()
                .filter_map(|(name, command)| {
                    command
                        .as_str()
                        .map(|command| (name.clone(), command.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The first match wins: a Next app also depends on React, so the order matters.
fn framework(angular_json: bool, dependencies: &BTreeSet<&str>) -> Option<NodeFramework> {
    if angular_json || dependencies.contains("@angular/core") {
        return Some(NodeFramework::Angular);
    }
    [
        ("next", NodeFramework::Next),
        ("svelte", NodeFramework::Svelte),
        ("vue", NodeFramework::Vue),
        ("react", NodeFramework::React),
    ]
    .into_iter()
    .find_map(|(dependency, framework)| dependencies.contains(dependency).then_some(framework))
}

fn test_runner(dependencies: &BTreeSet<&str>) -> Option<TestRunner> {
    [
        ("vitest", TestRunner::Vitest),
        ("jest", TestRunner::Jest),
        ("karma", TestRunner::Karma),
        ("@playwright/test", TestRunner::Playwright),
    ]
    .into_iter()
    .find_map(|(dependency, runner)| dependencies.contains(dependency).then_some(runner))
}
