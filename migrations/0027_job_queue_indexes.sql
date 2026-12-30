-- Every runner asks for a job every few seconds, and each new pipeline counts those of its repository that aren't over.
CREATE INDEX jobs_pending_idx ON jobs (pipeline_id) WHERE status = 'pending';
CREATE INDEX pipelines_active_idx ON pipelines (repository_id) WHERE status IN ('pending', 'running');
