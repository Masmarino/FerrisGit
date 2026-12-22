use std::path::PathBuf;

use async_trait::async_trait;
use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::pipeline_file_reader::PipelineFileReaderPort;
use ferrisgit_domain::repository_profile::RepositoryFilesPort;

use crate::error::blocking;
use crate::gix_reader::GixRepositoryReader;

pub struct GixPipelineFileReader {
    storage_root: PathBuf,
}

impl GixPipelineFileReader {
    pub fn new(storage_root: PathBuf) -> Self {
        Self { storage_root }
    }
}

#[async_trait]
impl PipelineFileReaderPort for GixPipelineFileReader {
    async fn read_file_at_revision(
        &self,
        repository_disk_path: &str,
        revision: &str,
        path: &str,
    ) -> Result<Option<Vec<u8>>, DomainError> {
        let full_path = self.storage_root.join(repository_disk_path);
        let revision = revision.to_string();
        let path = path.to_string();
        // Git work stays off the async executor: it once deadlocked a #[sqlx::test] runtime.
        blocking(move || GixRepositoryReader.read_file_at_revision(&full_path, &revision, &path))
            .await
    }

    async fn list_directory(
        &self,
        repository_disk_path: &str,
        revision: &str,
        directory: &str,
    ) -> Result<Vec<String>, DomainError> {
        let full_path = self.storage_root.join(repository_disk_path);
        let revision = revision.to_string();
        let directory = directory.to_string();
        blocking(move || {
            let entries = GixRepositoryReader
                .list_tree_names_at_revision(&full_path, &revision, &directory)?
                .unwrap_or_default();
            let mut names: Vec<String> = entries
                .into_iter()
                .filter(|entry| !entry.is_dir)
                .map(|entry| entry.name)
                .collect();
            names.sort();
            Ok::<_, crate::gix_reader::GitReadError>(names)
        })
        .await
    }

    async fn changed_paths(
        &self,
        repository_disk_path: &str,
        base_revision: &str,
        head_revision: &str,
    ) -> Result<Option<Vec<String>>, DomainError> {
        let full_path = self.storage_root.join(repository_disk_path);
        let base = base_revision.to_string();
        let head = head_revision.to_string();
        blocking(move || GixRepositoryReader.changed_paths(&full_path, &base, &head)).await
    }
}

#[async_trait]
impl RepositoryFilesPort for GixPipelineFileReader {
    async fn list_files_at_revision(
        &self,
        repository_disk_path: &str,
        revision: &str,
        max_depth: usize,
        skip: &[&str],
        limit: usize,
    ) -> Result<Vec<String>, DomainError> {
        let full_path = self.storage_root.join(repository_disk_path);
        let revision = revision.to_string();
        let skip: Vec<String> = skip.iter().map(|name| name.to_string()).collect();
        blocking(move || {
            let skip: Vec<&str> = skip.iter().map(String::as_str).collect();
            GixRepositoryReader
                .list_files_at_revision(&full_path, &revision, max_depth, &skip, limit)
                .map(Option::unwrap_or_default)
        })
        .await
    }

    async fn read_text_files_at_revision(
        &self,
        repository_disk_path: &str,
        revision: &str,
        paths: &[String],
        max_bytes: usize,
    ) -> Result<std::collections::BTreeMap<String, String>, DomainError> {
        let full_path = self.storage_root.join(repository_disk_path);
        let revision = revision.to_string();
        let paths = paths.to_vec();
        blocking(move || {
            GixRepositoryReader
                .read_text_files_at_revision(&full_path, &revision, &paths, max_bytes)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_git::git;

    fn init_repo_with_pipeline_file(dir: &std::path::Path) {
        let run = |args: &[&str]| git(dir, args);
        run(&["init", "-q"]);
        std::fs::write(dir.join(".ferrisgit-ci.yml"), "stages: [build]").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "add pipeline"]);
    }

    #[tokio::test]
    async fn reads_the_pipeline_files_content_at_the_given_revision() {
        let tmp = tempfile::tempdir().unwrap();
        init_repo_with_pipeline_file(tmp.path());
        let reader = GixRepositoryReader;
        let sha = reader.list_commits(tmp.path(), 1).unwrap()[0].sha.clone();

        let adapter = GixPipelineFileReader::new(tmp.path().parent().unwrap().to_path_buf());
        let disk_path = tmp.path().file_name().unwrap().to_str().unwrap();
        let content = adapter
            .read_file_at_revision(disk_path, &sha, ".ferrisgit-ci.yml")
            .await
            .unwrap();

        assert_eq!(content, Some(b"stages: [build]".to_vec()));
    }

    #[tokio::test]
    async fn lists_the_files_that_differ_between_two_commits() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let write = |path: &str, text: &str| {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        let commit = |message: &str| {
            git(dir, &["add", "-A"]);
            git(dir, &["commit", "-q", "--allow-empty", "-m", message]);
            GixRepositoryReader.list_commits(dir, 1).unwrap()[0]
                .sha
                .clone()
        };
        git(dir, &["init", "-q"]);
        write("README.md", "hello\n");
        write("src/main.rs", "fn main() {}\n");
        write("src/deep/er/lib.rs", "// lib\n");
        write("gone/file.txt", "x\n");
        write("becomes-a-folder", "x\n");
        let base = commit("base");

        write("src/main.rs", "fn main() { todo!() }\n");
        write("new/folder/file.txt", "x\n");
        std::fs::remove_dir_all(dir.join("gone")).unwrap();
        std::fs::remove_file(dir.join("becomes-a-folder")).unwrap();
        write("becomes-a-folder/inside.txt", "x\n");
        let head = commit("head");
        let empty = commit("empty");

        let adapter = GixPipelineFileReader::new(dir.parent().unwrap().to_path_buf());
        let disk_path = dir.file_name().unwrap().to_str().unwrap();
        let changed = |from: String, to: String| {
            let adapter = &adapter;
            async move { adapter.changed_paths(disk_path, &from, &to).await.unwrap() }
        };

        let expected: Vec<String> = [
            "becomes-a-folder",
            "becomes-a-folder/inside.txt",
            "gone/file.txt",
            "new/folder/file.txt",
            "src/main.rs",
        ]
        .iter()
        .map(|path| path.to_string())
        .collect();
        assert_eq!(
            changed(base.clone(), head.clone()).await,
            Some(expected.clone())
        );
        assert_eq!(
            changed(head.clone(), base.clone()).await,
            Some(expected),
            "the same files whichever way round"
        );
        assert_eq!(changed(head.clone(), empty).await, Some(vec![]));
        assert_eq!(changed("0".repeat(40), head.clone()).await, None);
        assert_eq!(changed(head, "not-a-sha".to_string()).await, None);
    }

    #[tokio::test]
    async fn returns_none_when_the_pipeline_file_does_not_exist_at_that_revision() {
        let tmp = tempfile::tempdir().unwrap();
        init_repo_with_pipeline_file(tmp.path());
        let reader = GixRepositoryReader;
        let sha = reader.list_commits(tmp.path(), 1).unwrap()[0].sha.clone();

        let adapter = GixPipelineFileReader::new(tmp.path().parent().unwrap().to_path_buf());
        let disk_path = tmp.path().file_name().unwrap().to_str().unwrap();
        let content = adapter
            .read_file_at_revision(disk_path, &sha, "no-such-file.yml")
            .await
            .unwrap();

        assert_eq!(content, None);
    }

    #[tokio::test]
    async fn lists_files_and_folders_breadth_first_without_entering_skipped_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for (path, text) in [
            ("Cargo.toml", "[workspace]"),
            ("crates/api/Cargo.toml", "[package]"),
            ("crates/api/src/deep/four/levels.rs", ""),
            ("frontend/package.json", "{}"),
            ("node_modules/left-pad/package.json", "{}"),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        git(dir, &["init", "-q"]);
        git(dir, &["add", "-f", "."]);
        git(dir, &["commit", "-q", "-m", "layout"]);
        let sha = GixRepositoryReader.list_commits(dir, 1).unwrap()[0]
            .sha
            .clone();
        let adapter = GixPipelineFileReader::new(dir.parent().unwrap().to_path_buf());
        let disk_path = dir.file_name().unwrap().to_str().unwrap();

        let paths = adapter
            .list_files_at_revision(disk_path, &sha, 3, &["node_modules"], 100)
            .await
            .unwrap();

        assert_eq!(
            paths,
            [
                "Cargo.toml",
                "crates/",
                "frontend/",
                "node_modules/",
                "crates/api/",
                "frontend/package.json",
                "crates/api/Cargo.toml",
                "crates/api/src/",
                "crates/api/src/deep/",
            ]
        );
        let cut = adapter
            .list_files_at_revision(disk_path, &sha, 3, &[], 2)
            .await
            .unwrap();
        assert_eq!(cut, ["Cargo.toml", "crates/"]);
    }

    #[tokio::test]
    async fn reads_the_text_files_asked_for_and_leaves_out_the_others() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::create_dir_all(dir.join("web")).unwrap();
        std::fs::write(dir.join("go.mod"), "go 1.22\n").unwrap();
        std::fs::write(dir.join("web/package.json"), "{\"name\":\"web\"}").unwrap();
        std::fs::write(dir.join("big.json"), "x".repeat(64)).unwrap();
        std::fs::write(dir.join("binary.json"), [0xff_u8, 0xfe, 0x00]).unwrap();
        git(dir, &["init", "-q"]);
        git(dir, &["add", "."]);
        git(dir, &["commit", "-q", "-m", "files"]);
        let sha = GixRepositoryReader.list_commits(dir, 1).unwrap()[0]
            .sha
            .clone();
        let adapter = GixPipelineFileReader::new(dir.parent().unwrap().to_path_buf());
        let disk_path = dir.file_name().unwrap().to_str().unwrap();
        let asked: Vec<String> = [
            "go.mod",
            "web/package.json",
            "big.json",
            "binary.json",
            "missing.toml",
            "web",
        ]
        .iter()
        .map(|path| path.to_string())
        .collect();

        let texts = adapter
            .read_text_files_at_revision(disk_path, &sha, &asked, 32)
            .await
            .unwrap();

        assert_eq!(
            texts.keys().collect::<Vec<_>>(),
            ["go.mod", "web/package.json"]
        );
        assert_eq!(texts["go.mod"], "go 1.22\n");
    }
}
