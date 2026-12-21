-- The branch or tag a pipeline runs for. Both stay empty on a merge request pipeline, and on the pipelines created before.
ALTER TABLE pipelines
    ADD COLUMN ref_kind TEXT CHECK (ref_kind IN ('branch', 'tag')),
    ADD COLUMN ref_name TEXT,
    ADD CONSTRAINT pipelines_ref_complete CHECK ((ref_kind IS NULL) = (ref_name IS NULL));

-- Protected variables only reach the jobs of protected branches. Every existing one becomes protected: since any pushed
-- branch runs its own pipeline file, whoever can push could otherwise read them all.
ALTER TABLE repository_ci_variables
    ADD COLUMN protected BOOLEAN NOT NULL DEFAULT true;
