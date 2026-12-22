-- Push mirrors: a repository publishing some of its branches and tags to another Git server.
CREATE TABLE push_mirrors (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id UUID NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    url TEXT NOT NULL,
    username TEXT,
    -- Encrypted with the settings key, like the CI variables. Never sent back.
    password_encrypted BYTEA,
    branches TEXT[] NOT NULL DEFAULT '{}',
    tags TEXT[] NOT NULL DEFAULT '{}',
    releases_only BOOLEAN NOT NULL DEFAULT false,
    force_push BOOLEAN NOT NULL DEFAULT false,
    active BOOLEAN NOT NULL DEFAULT true,
    last_run_at TIMESTAMPTZ,
    last_success_at TIMESTAMPTZ,
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX push_mirrors_repository_idx ON push_mirrors (repository_id);
