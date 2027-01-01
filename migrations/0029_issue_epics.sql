-- The page of an epic lists its issues, and every list of issues counts them.
CREATE INDEX issues_parent_issue_idx ON issues (parent_issue_id) WHERE parent_issue_id IS NOT NULL;
