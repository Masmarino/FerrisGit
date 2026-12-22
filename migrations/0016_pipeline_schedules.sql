-- Pipelines that start on their own, at the times of a cron expression, on a branch.
CREATE TABLE pipeline_schedules (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id UUID NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    description TEXT NOT NULL,
    cron TEXT NOT NULL,
    timezone TEXT NOT NULL,
    branch TEXT NOT NULL,
    variables JSONB NOT NULL DEFAULT '{}',
    active BOOLEAN NOT NULL DEFAULT true,
    -- Whose rights its pipelines run with: whoever saved it last.
    owner_id UUID REFERENCES users (id) ON DELETE SET NULL,
    -- NULL while paused.
    next_run_at TIMESTAMPTZ,
    last_run_at TIMESTAMPTZ,
    last_error TEXT,
    last_pipeline_id UUID REFERENCES pipelines (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX pipeline_schedules_repository_idx ON pipeline_schedules (repository_id);
CREATE INDEX pipeline_schedules_due_idx ON pipeline_schedules (next_run_at) WHERE active;
CREATE INDEX pipeline_schedules_owner_idx ON pipeline_schedules (owner_id) WHERE owner_id IS NOT NULL;

ALTER TABLE pipelines DROP CONSTRAINT pipelines_source_check;
ALTER TABLE pipelines ADD CONSTRAINT pipelines_source_check
    CHECK (source IN ('push', 'merge_request_event', 'web', 'schedule'));
-- The schedule that started a pipeline.
ALTER TABLE pipelines ADD COLUMN schedule_id UUID REFERENCES pipeline_schedules (id) ON DELETE SET NULL;
CREATE INDEX pipelines_schedule_id_idx ON pipelines (schedule_id) WHERE schedule_id IS NOT NULL;
