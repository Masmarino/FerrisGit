//! The pipeline files of a commit: the main one and the workflows.

use ferrisgit_domain::error::DomainError;
use ferrisgit_domain::pipeline_definition::{PipelineDefinition, parse_pipeline_definition};
use ferrisgit_domain::workflow::{
    MAX_WORKFLOWS, WORKFLOWS_DIR, is_workflow_key, workflow_key_of_file, workflow_paths,
};
use uuid::Uuid;

use super::CreatePipelineUseCase;

/// A pipeline file at a commit: the main one, or a workflow.
#[derive(Debug, Clone, PartialEq)]
pub struct PipelineFile {
    /// The workflow's key; `None` for the main pipeline file.
    pub key: Option<String>,
    pub path: String,
    /// What it says, or why it can't be read.
    pub definition: Result<PipelineDefinition, String>,
}

impl PipelineFile {
    pub(super) fn describe(&self) -> String {
        match &self.key {
            Some(key) => format!("workflow '{key}'"),
            None => "the pipeline file".to_string(),
        }
    }
}

impl CreatePipelineUseCase {
    /// The pipeline files of the repository at `commit_sha`, for a list of what can be started. Errors are what CI
    /// being off means: no file.
    pub async fn files_at(
        &self,
        repository_id: Uuid,
        repository_disk_path: &str,
        commit_sha: &str,
    ) -> Result<Vec<PipelineFile>, DomainError> {
        let settings = self
            .repository_settings
            .get_or_create_default(repository_id)
            .await?;
        self.pipeline_files(
            repository_disk_path,
            commit_sha,
            &settings.pipeline_file_path,
        )
        .await
    }

    /// The main pipeline file, then the workflows, by key. At most `MAX_WORKFLOWS` workflows are read.
    pub(super) async fn pipeline_files(
        &self,
        repository_disk_path: &str,
        commit_sha: &str,
        main_path: &str,
    ) -> Result<Vec<PipelineFile>, DomainError> {
        let mut files = Vec::new();
        if let Some(main) = self
            .read_file(repository_disk_path, commit_sha, None, main_path)
            .await?
        {
            files.push(main);
        }
        let names = self
            .file_reader
            .list_directory(repository_disk_path, commit_sha, WORKFLOWS_DIR)
            .await?;
        let mut keys: Vec<&str> = names
            .iter()
            .filter(|name| format!("{WORKFLOWS_DIR}/{name}") != main_path)
            .filter_map(|name| workflow_key_of_file(name))
            .collect();
        keys.dedup();
        for key in keys.into_iter().take(MAX_WORKFLOWS) {
            if let Some(file) = self
                .read_workflow(repository_disk_path, commit_sha, key)
                .await?
            {
                files.push(file);
            }
        }
        Ok(files)
    }

    pub(super) async fn read_workflow(
        &self,
        repository_disk_path: &str,
        commit_sha: &str,
        key: &str,
    ) -> Result<Option<PipelineFile>, DomainError> {
        if !is_workflow_key(key) {
            return Ok(None);
        }
        for path in workflow_paths(key) {
            if let Some(file) = self
                .read_file(repository_disk_path, commit_sha, Some(key), &path)
                .await?
            {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }

    pub(super) async fn read_file(
        &self,
        repository_disk_path: &str,
        commit_sha: &str,
        key: Option<&str>,
        path: &str,
    ) -> Result<Option<PipelineFile>, DomainError> {
        let definition = match self
            .file_reader
            .read_file_at_revision(repository_disk_path, commit_sha, path)
            .await
        {
            Ok(None) => return Ok(None),
            Ok(Some(bytes)) => match String::from_utf8(bytes) {
                // Off the async threads: a file within the limits can still take a while.
                Ok(yaml) => tokio::task::spawn_blocking(move || {
                    parse_pipeline_definition(&yaml).map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| DomainError::Infrastructure(e.to_string()))?,
                Err(e) => Err(format!("pipeline file is not valid UTF-8: {e}")),
            },
            // Too large to be read: said like any other mistake in the file.
            Err(DomainError::Validation(reason)) => Err(reason),
            Err(e) => return Err(e),
        };
        Ok(Some(PipelineFile {
            key: key.map(str::to_string),
            path: path.to_string(),
            definition,
        }))
    }
}
