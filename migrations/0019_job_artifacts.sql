-- What a job keeps once it ends (#6): its file's `artifacts`, then the archive it uploaded.
ALTER TABLE jobs
    ADD COLUMN artifact_paths TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN artifact_when TEXT,
    ADD COLUMN artifact_expire_seconds BIGINT;

CREATE TABLE job_artifacts (
    job_id UUID PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
    repository_id UUID NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    disk_path TEXT NOT NULL,
    size_bytes BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX job_artifacts_expires_idx ON job_artifacts (expires_at);

ALTER TABLE system_settings
    ADD COLUMN max_artifact_size_mb INTEGER NOT NULL DEFAULT 100;
