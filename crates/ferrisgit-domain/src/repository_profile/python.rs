use super::text::{file_name, join, major_minor_in, toml_has_table, toml_string};
use super::{DetectedProject, ProjectKind, PythonTool, Tree};

/// A folder with a `pyproject.toml`, or only a `requirements.txt`.
pub(super) fn python_projects(tree: &Tree) -> Vec<DetectedProject> {
    let mut dirs = tree.dirs_with("pyproject.toml");
    for dir in tree.dirs_with("requirements.txt") {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs.into_iter()
        .map(|dir| {
            let pyproject = tree.read(&dir, "pyproject.toml").unwrap_or_default();
            let tool = if tree.has(&dir, "uv.lock") {
                PythonTool::Uv
            } else if tree.has(&dir, "poetry.lock") || toml_has_table(pyproject, "tool.poetry") {
                PythonTool::Poetry
            } else {
                PythonTool::Pip
            };
            let python_version = tree
                .read(&dir, ".python-version")
                .and_then(major_minor_in)
                .or_else(|| {
                    toml_string(pyproject, "requires-python")
                        .and_then(|range| major_minor_in(&range))
                });
            let has_test_files = tree.paths.iter().any(|path| {
                path.starts_with(&join(&dir, "tests/")) && file_name(path).starts_with("test_")
            });
            DetectedProject {
                evidence: tree.evidence(
                    &dir,
                    &[
                        "pyproject.toml",
                        "requirements.txt",
                        "uv.lock",
                        "poetry.lock",
                    ],
                ),
                kind: ProjectKind::Python {
                    tool,
                    python_version,
                    pytest: pyproject.contains("pytest") || has_test_files,
                    ruff: pyproject.contains("ruff")
                        || tree.has(&dir, "ruff.toml")
                        || tree.has(&dir, ".ruff.toml"),
                },
                dir,
            }
        })
        .collect()
}
