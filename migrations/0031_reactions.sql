-- An emoji someone left on an issue, a merge request, or one of their comments.
CREATE TABLE reactions (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    issue_id uuid REFERENCES issues (id) ON DELETE CASCADE,
    merge_request_id uuid REFERENCES merge_requests (id) ON DELETE CASCADE,
    issue_comment_id uuid REFERENCES issue_comments (id) ON DELETE CASCADE,
    merge_request_comment_id uuid REFERENCES merge_request_comments (id) ON DELETE CASCADE,
    user_id uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name text NOT NULL,
    CHECK (num_nonnulls(issue_id, merge_request_id) = 1),
    -- A comment comes with the issue or the merge request it is on: one query finds the reactions of a page.
    CHECK (issue_comment_id IS NULL OR issue_id IS NOT NULL),
    CHECK (merge_request_comment_id IS NULL OR merge_request_id IS NOT NULL),
    UNIQUE NULLS NOT DISTINCT (issue_id, merge_request_id, issue_comment_id, merge_request_comment_id, user_id, name)
);
CREATE INDEX reactions_merge_request_idx ON reactions (merge_request_id) WHERE merge_request_id IS NOT NULL;
CREATE INDEX reactions_issue_comment_idx ON reactions (issue_comment_id) WHERE issue_comment_id IS NOT NULL;
CREATE INDEX reactions_merge_request_comment_idx ON reactions (merge_request_comment_id)
    WHERE merge_request_comment_id IS NOT NULL;
CREATE INDEX reactions_user_idx ON reactions (user_id);
