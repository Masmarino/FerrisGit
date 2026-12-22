-- Several pipeline files per repository (#136): the main one, and the workflows under .ferrisgit/workflows/.

-- The workflow a pipeline ran: its key, the name of its file without .yml, NULL for the main pipeline file. And what it
-- was called by its `name`, when it had one, as the file said at that commit.
ALTER TABLE pipelines ADD COLUMN workflow TEXT;
ALTER TABLE pipelines ADD COLUMN workflow_name TEXT;
CREATE INDEX pipelines_repository_workflow_idx ON pipelines (repository_id, workflow, created_at DESC);

-- A job brought by a call to another workflow receives only the CI variables of the repository the call names, and
-- none of the variables its pipeline was started with. NULL for every other job.
ALTER TABLE jobs ADD COLUMN secrets TEXT[];

-- The workflow a schedule starts, NULL for the main pipeline file.
ALTER TABLE pipeline_schedules ADD COLUMN workflow TEXT;
