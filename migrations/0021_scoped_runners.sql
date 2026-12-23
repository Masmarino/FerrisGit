-- Runners of a group, a repository or a user's personal repositories (#68). With none of the three set, a runner serves
-- the whole instance, like every runner before this migration.
ALTER TABLE runners
    ADD COLUMN group_id UUID REFERENCES groups(id) ON DELETE CASCADE,
    ADD COLUMN repository_id UUID REFERENCES repositories(id) ON DELETE CASCADE,
    ADD COLUMN user_id UUID REFERENCES users(id) ON DELETE CASCADE,
    ADD CONSTRAINT runners_one_scope CHECK (num_nonnulls(group_id, repository_id, user_id) <= 1);

CREATE INDEX runners_group_idx ON runners (group_id) WHERE group_id IS NOT NULL;
CREATE INDEX runners_repository_idx ON runners (repository_id) WHERE repository_id IS NOT NULL;
CREATE INDEX runners_user_idx ON runners (user_id) WHERE user_id IS NOT NULL;

-- The token machines present to register themselves in one of those scopes, at most one per scope. The instance's stays in
-- system_settings. Only its SHA-256 is kept.
CREATE TABLE runner_registration_tokens (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    group_id UUID UNIQUE REFERENCES groups(id) ON DELETE CASCADE,
    repository_id UUID UNIQUE REFERENCES repositories(id) ON DELETE CASCADE,
    user_id UUID UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (num_nonnulls(group_id, repository_id, user_id) = 1)
);

-- The repositories that refuse the instance's runners. No row: they are accepted.
CREATE TABLE repositories_with_own_runners_only (
    repository_id UUID PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE
);
