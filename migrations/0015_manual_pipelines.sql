-- A job declared with `rules: { manual: true }` waits in the `manual` status until someone starts it.
ALTER TABLE jobs DROP CONSTRAINT jobs_status_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_status_check
    CHECK (status = ANY (ARRAY['pending'::text, 'running'::text, 'success'::text, 'failed'::text, 'canceled'::text, 'skipped'::text, 'manual'::text]));
ALTER TABLE jobs ADD COLUMN manual BOOLEAN NOT NULL DEFAULT false;
-- Who started a manual job.
ALTER TABLE jobs ADD COLUMN started_by UUID REFERENCES users (id) ON DELETE SET NULL;

-- What started a pipeline, as `CI_PIPELINE_SOURCE` names it.
ALTER TABLE pipelines ADD COLUMN source TEXT NOT NULL DEFAULT 'push'
    CHECK (source IN ('push', 'merge_request_event', 'web'));
UPDATE pipelines SET source = 'merge_request_event' WHERE merge_request_id IS NOT NULL;

-- The variables someone set when starting a pipeline by hand.
CREATE TABLE pipeline_variables (
    pipeline_id UUID NOT NULL REFERENCES pipelines (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (pipeline_id, key)
);

CREATE INDEX jobs_started_by_idx ON jobs (started_by) WHERE started_by IS NOT NULL;
