-- Machine-readable reports a job attaches to its pipeline (#7): SARIF, LCOV, Cobertura, CycloneDX and JUnit.
CREATE TABLE job_reports (
    id UUID PRIMARY KEY,
    job_id UUID NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    pipeline_id UUID NOT NULL REFERENCES pipelines(id) ON DELETE CASCADE,
    repository_id UUID NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    format TEXT NOT NULL CHECK (format IN ('sarif', 'lcov', 'cobertura', 'cyclonedx', 'junit')),
    name TEXT NOT NULL,
    encoding TEXT NOT NULL CHECK (encoding IN ('json', 'xml', 'text')),
    disk_path TEXT NOT NULL,
    size_bytes BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (job_id, format, name)
);

CREATE INDEX job_reports_pipeline_idx ON job_reports (pipeline_id, created_at);

-- The token a job's script gets as CI_JOB_TOKEN: it attaches reports to that job only, and only until the job ends.
-- Only its SHA-256 is kept.
CREATE TABLE job_tokens (
    job_id UUID PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
