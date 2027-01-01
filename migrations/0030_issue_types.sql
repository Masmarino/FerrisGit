-- The types of issue a repository or a group defines, or redefines: a row with the key of an inherited type replaces it
-- there. The types every repository starts with are in the code.
CREATE TABLE issue_types (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id uuid REFERENCES repositories (id) ON DELETE CASCADE,
    group_id uuid REFERENCES groups (id) ON DELETE CASCADE,
    key text NOT NULL,
    name text NOT NULL,
    description text NOT NULL,
    icon text NOT NULL,
    color text NOT NULL,
    level text NOT NULL CHECK (level IN ('epic', 'standard', 'subtask')),
    template text NOT NULL,
    fields jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT issue_types_scope_xor CHECK (num_nonnulls(repository_id, group_id) = 1),
    UNIQUE (repository_id, key),
    UNIQUE (group_id, key)
);

-- Which types are offered, in which order, and the one a new issue has. The nearest scope that has a row decides.
CREATE TABLE issue_type_schemes (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    repository_id uuid UNIQUE REFERENCES repositories (id) ON DELETE CASCADE,
    group_id uuid UNIQUE REFERENCES groups (id) ON DELETE CASCADE,
    type_order text[] NOT NULL,
    disabled text[] NOT NULL,
    default_key text,
    CONSTRAINT issue_type_schemes_scope_xor CHECK (num_nonnulls(repository_id, group_id) = 1)
);

-- What was entered in the fields of its type, by field key.
ALTER TABLE issues ADD COLUMN fields jsonb NOT NULL DEFAULT '{}';

-- How many issues have each type.
CREATE INDEX issues_repository_kind_idx ON issues (repository_id, kind);
