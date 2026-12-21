-- The pipeline that this one runs again.
ALTER TABLE pipelines ADD COLUMN rerun_of UUID REFERENCES pipelines (id) ON DELETE SET NULL;

CREATE INDEX pipelines_rerun_of_idx ON pipelines (rerun_of) WHERE rerun_of IS NOT NULL;
