-- Whether the pipeline was started on what only a Maintainer could have chosen: without it, its jobs never get the
-- protected CI variables, whatever is protected later. Those that exist keep what they had.
ALTER TABLE pipelines ADD COLUMN trusted boolean NOT NULL DEFAULT true;
ALTER TABLE pipelines ALTER COLUMN trusted SET DEFAULT false;

-- What a job writes while it runs, after `jobs.logs`: adding to one long text wrote all of it again for each piece.
CREATE TABLE job_log_pieces (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    job_id uuid NOT NULL REFERENCES jobs (id) ON DELETE CASCADE,
    content text NOT NULL
);
CREATE INDEX job_log_pieces_job_idx ON job_log_pieces (job_id, id);

-- The size of the whole log, its pieces included.
ALTER TABLE jobs ADD COLUMN log_bytes integer NOT NULL DEFAULT 0;
UPDATE jobs SET log_bytes = octet_length(logs) WHERE logs <> '';
DROP INDEX jobs_logs_to_purge_idx;
CREATE INDEX jobs_logs_to_purge_idx ON jobs (finished_at) WHERE log_bytes > 0;

-- Runners are shared out by how much each repository runs already.
CREATE INDEX jobs_running_idx ON jobs (pipeline_id) WHERE status = 'running';

-- The masked values that were replaced or deleted, still hidden from the logs of the jobs that were given them.
CREATE TABLE former_ci_secrets (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    repository_id uuid NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    key text NOT NULL,
    encrypted_value bytea NOT NULL,
    replaced_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX former_ci_secrets_repository_idx ON former_ci_secrets (repository_id, replaced_at);

-- No limit until an administrator sets one.
ALTER TABLE system_settings
    ADD COLUMN max_repository_size_mb integer CHECK (max_repository_size_mb > 0),
    ADD COLUMN max_repositories_per_user integer CHECK (max_repositories_per_user >= 0);
