-- What the analyses of a commit find (#18), read from the SARIF reports of the jobs.

-- A rule as a scan described it, once per wording: a scan can't change what another one said.
CREATE TABLE finding_rules (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    repository_id uuid NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    digest text NOT NULL,
    rule_id text NOT NULL,
    title text NOT NULL,
    help text NOT NULL,
    url text,
    UNIQUE (repository_id, digest)
);

-- One analysis of one commit. `source` is what analysed, `name` the name of its report.
CREATE TABLE scans (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id uuid NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    pipeline_id uuid NOT NULL REFERENCES pipelines (id) ON DELETE CASCADE,
    job_id uuid NOT NULL REFERENCES jobs (id) ON DELETE CASCADE,
    merge_request_id uuid REFERENCES merge_requests (id) ON DELETE CASCADE,
    source text NOT NULL,
    name text NOT NULL,
    commit_sha text NOT NULL,
    -- When the first pipeline of this commit started: one run again later doesn't make the commit newer.
    commit_at timestamptz NOT NULL,
    -- Why the findings may not be all there.
    problem text,
    total integer NOT NULL,
    -- Null when there was no baseline to compare with.
    new_count integer,
    closed_count integer,
    created_at timestamptz NOT NULL,
    UNIQUE (job_id, name, source)
);
CREATE INDEX scans_pipeline_idx ON scans (pipeline_id);
CREATE INDEX scans_repository_idx ON scans (repository_id, created_at);
CREATE INDEX scans_merge_request_idx ON scans (merge_request_id, source, name, commit_at)
    WHERE merge_request_id IS NOT NULL;

-- What the last scan of a merge request brings that its target branch doesn't have.
CREATE TABLE scan_findings (
    scan_id uuid NOT NULL REFERENCES scans (id) ON DELETE CASCADE,
    fingerprint text NOT NULL,
    rule_ref bigint NOT NULL REFERENCES finding_rules (id),
    severity text NOT NULL CHECK (severity IN ('info', 'low', 'medium', 'high', 'critical')),
    message text NOT NULL,
    path text NOT NULL,
    first_line integer,
    last_line integer,
    PRIMARY KEY (scan_id, fingerprint)
);
CREATE INDEX scan_findings_rule_idx ON scan_findings (rule_ref);

-- The findings of a branch, kept from one scan to the next.
CREATE TABLE finding_baselines (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id uuid NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    branch text NOT NULL,
    source text NOT NULL,
    name text NOT NULL,
    -- The pipeline that made it has nothing to compare with.
    first_pipeline_id uuid NOT NULL,
    commit_sha text NOT NULL,
    commit_at timestamptz NOT NULL,
    problem text,
    scanned_at timestamptz NOT NULL,
    UNIQUE (repository_id, branch, source, name)
);

CREATE TABLE findings (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    baseline_id uuid NOT NULL REFERENCES finding_baselines (id) ON DELETE CASCADE,
    fingerprint text NOT NULL,
    rule_ref bigint NOT NULL REFERENCES finding_rules (id),
    severity text NOT NULL CHECK (severity IN ('info', 'low', 'medium', 'high', 'critical')),
    message text NOT NULL,
    path text NOT NULL,
    first_line integer,
    last_line integer,
    first_seen_at timestamptz NOT NULL,
    last_seen_at timestamptz NOT NULL,
    -- Later than `first_seen_at` for one that was closed and came back.
    opened_at timestamptz NOT NULL,
    opened_commit text NOT NULL,
    opened_pipeline_id uuid NOT NULL,
    closed_at timestamptz,
    closed_commit text,
    closed_pipeline_id uuid,
    UNIQUE (baseline_id, fingerprint)
);
CREATE INDEX findings_rule_idx ON findings (rule_ref);
