//! Works out what a repository is made of from its files, so that the pipeline editor can propose a pipeline that fits
//! it: which projects it holds (Rust, Node, Go, Python), where they live, which versions and tools they use, and
//! whether it ships a Dockerfile or a Helm chart. This is pure code: the caller lists the files and reads the few that
//! this module asks for.

mod go;
mod node;
mod python;
mod rust;
#[cfg(test)]
mod tests;
mod text;

use crate::error::DomainError;
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

use self::text::*;
use self::{go::go_projects, node::node_projects, python::python_projects, rust::rust_projects};

/// How many folders deep the listing goes, enough for `frontend/` or `apps/web/`. Deeper projects are rare and listing
/// them costs more.
pub const MAX_DEPTH: usize = 3;

/// The listing stops after this many entries, so that a huge repository still answers quickly with what was seen so
/// far.
pub const MAX_FILES: usize = 5_000;

/// Folders of build output and downloaded dependencies: never a project of their own, and often huge.
pub const SKIPPED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "vendor",
    "dist",
    "build",
    ".angular",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    "coverage",
    // `.sqlx` holds sqlx's offline query data, often hundreds of files. Only whether it exists matters.
    ".sqlx",
];

/// A manifest larger than this is not read: real ones are a few KiB.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

/// At most this many manifests are read, shallowest first, so that a repository with thousands of them cannot make
/// opening the editor slow.
pub const MAX_MANIFESTS: usize = 200;

/// The files whose content is read. The others only matter by their presence (lockfiles, Dockerfile).
const READ_NAMES: &[&str] = &[
    "Cargo.toml",
    "rust-toolchain.toml",
    "rust-toolchain",
    "package.json",
    ".nvmrc",
    ".node-version",
    "go.mod",
    "pyproject.toml",
    ".python-version",
];

/// The files of a commit, read without checking it out. Paths are repo-relative and `/`-separated.
#[async_trait]
pub trait RepositoryFilesPort: Send + Sync {
    /// Every file and folder at most `max_depth` levels down, without entering the folders named in `skip`, and
    /// stopping after `limit` entries. Folders end with `/`, skipped ones included.
    async fn list_files_at_revision(
        &self,
        repository_disk_path: &str,
        revision: &str,
        max_depth: usize,
        skip: &[&str],
        limit: usize,
    ) -> Result<Vec<String>, DomainError>;

    /// The text of each path that is a UTF-8 file of at most `max_bytes`, keyed by path. Anything else is left out, and
    /// a file over the limit is never loaded.
    async fn read_text_files_at_revision(
        &self,
        repository_disk_path: &str,
        revision: &str,
        paths: &[String],
        max_bytes: usize,
    ) -> Result<BTreeMap<String, String>, DomainError>;
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryProfile {
    pub projects: Vec<DetectedProject>,
    /// Folders holding a Dockerfile (`""` for the root).
    pub dockerfiles: Vec<String>,
    /// Folders holding a Helm chart (`Chart.yaml`).
    pub helm_charts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DetectedProject {
    /// The project's folder, `""` for the root.
    pub dir: String,
    /// The files that identified the project, shown to explain the proposal.
    pub evidence: Vec<String>,
    #[serde(flatten)]
    pub kind: ProjectKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProjectKind {
    #[serde(rename_all = "camelCase")]
    Rust {
        workspace: bool,
        /// The toolchain the repository pins (`rust-toolchain.toml`), or else the `rust-version` it requires.
        toolchain: Option<String>,
        /// A `.sqlx` folder, at its root or in a crate: queries checked against saved metadata, so the build needs no
        /// database.
        sqlx_offline: bool,
        /// sqlx with its PostgreSQL driver: its `#[sqlx::test]` tests need a running PostgreSQL.
        sqlx_postgres: bool,
    },
    #[serde(rename_all = "camelCase")]
    Node {
        package_manager: PackageManager,
        /// The major version asked for by `.nvmrc`, `.node-version` or `engines.node`.
        node_version: Option<String>,
        scripts: BTreeMap<String, String>,
        framework: Option<NodeFramework>,
        /// The test runner, when the dependencies name one.
        test_runner: Option<TestRunner>,
    },
    #[serde(rename_all = "camelCase")]
    Go {
        /// `major.minor` from the `go` line of `go.mod`.
        go_version: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Python {
        tool: PythonTool,
        /// `major.minor` from `.python-version` or `requires-python`.
        python_version: Option<String>,
        pytest: bool,
        ruff: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PackageManager {
    Npm,
    Pnpm,
    /// Yarn 1, whose lockfile is frozen with `--frozen-lockfile`.
    YarnClassic,
    /// Yarn 2 and later (`--immutable`).
    Yarn,
    Bun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum NodeFramework {
    Angular,
    React,
    Vue,
    Svelte,
    Next,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TestRunner {
    Vitest,
    Jest,
    /// Needs a browser: the default node image has none.
    Karma,
    Playwright,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PythonTool {
    Pip,
    Poetry,
    Uv,
}

/// The listed files whose content `detect` needs: manifests and version files at the root of a project.
pub fn files_to_read(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter(|path| READ_NAMES.contains(&file_name(path)))
        .take(MAX_MANIFESTS)
        .cloned()
        .collect()
}

/// What the repository holds, given its file list and the contents of the `files_to_read` that could be read.
pub fn detect(paths: &[String], contents: &BTreeMap<String, String>) -> RepositoryProfile {
    let tree = Tree::new(paths, contents);
    let mut projects = rust_projects(&tree);
    projects.extend(node_projects(&tree));
    projects.extend(go_projects(&tree));
    projects.extend(python_projects(&tree));
    RepositoryProfile {
        projects,
        dockerfiles: tree.dirs_with("Dockerfile"),
        helm_charts: tree.dirs_with("Chart.yaml"),
    }
}

/// The commit's files as `detect` sees them: which ones exist, and the text of those that were read.
struct Tree<'a> {
    paths: &'a [String],
    present: BTreeSet<&'a str>,
    contents: &'a BTreeMap<String, String>,
}

impl<'a> Tree<'a> {
    fn new(paths: &'a [String], contents: &'a BTreeMap<String, String>) -> Self {
        Self {
            paths,
            present: paths.iter().map(String::as_str).collect(),
            contents,
        }
    }

    fn has(&self, dir: &str, name: &str) -> bool {
        self.present.contains(join(dir, name).as_str())
    }

    fn read(&self, dir: &str, name: &str) -> Option<&'a str> {
        self.contents.get(&join(dir, name)).map(String::as_str)
    }

    /// The folders holding a file of that name, shallowest first, then by name.
    fn dirs_with(&self, name: &str) -> Vec<String> {
        let mut dirs: Vec<String> = self
            .paths
            .iter()
            .filter(|path| file_name(path) == name)
            .map(|path| parent(path).to_string())
            .collect();
        dirs.sort_by(|a, b| depth(a).cmp(&depth(b)).then_with(|| a.cmp(b)));
        dirs
    }

    /// The files among `names` that `dir` contains, as repo-relative paths. They are the evidence a project was
    /// recognised by.
    fn evidence(&self, dir: &str, names: &[&str]) -> Vec<String> {
        names
            .iter()
            .filter(|name| self.has(dir, name))
            .map(|name| join(dir, name))
            .collect()
    }

    /// A folder of that name in `dir` or below it, listed with its trailing `/`.
    fn has_folder_inside(&self, dir: &str, name: &str) -> bool {
        let folder = format!("{name}/");
        self.paths.iter().any(|path| {
            path.strip_suffix(&folder).is_some_and(|before| {
                (before.is_empty() || before.ends_with('/'))
                    && is_inside(before.trim_end_matches('/'), dir)
            })
        })
    }

    /// Whether a Cargo.toml in `dir` or below declares sqlx with its `postgres` feature, on a single line as workspaces
    /// usually write it.
    fn declares_sqlx_postgres(&self, dir: &str) -> bool {
        self.contents.iter().any(|(path, text)| {
            file_name(path) == "Cargo.toml"
                && is_inside(parent(path), dir)
                && text.lines().any(|line| {
                    line.trim_start().starts_with("sqlx") && line.contains("\"postgres\"")
                })
        })
    }
}
