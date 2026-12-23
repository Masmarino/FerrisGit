-- Both engines at once (#133): a job with tags waits for a runner, the others run on Kubernetes. Instances keep the engine
-- they have.
ALTER TABLE system_settings DROP CONSTRAINT system_settings_execution_engine_check;
ALTER TABLE system_settings ADD CONSTRAINT system_settings_execution_engine_check
    CHECK (execution_engine = ANY (ARRAY['docker-runners'::text, 'kubernetes'::text, 'kubernetes-and-runners'::text]));

ALTER TABLE pipelines DROP CONSTRAINT pipelines_execution_engine_check;
ALTER TABLE pipelines ADD CONSTRAINT pipelines_execution_engine_check
    CHECK (execution_engine = ANY (ARRAY['docker-runners'::text, 'kubernetes'::text, 'kubernetes-and-runners'::text]));
