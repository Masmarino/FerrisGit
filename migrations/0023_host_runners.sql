-- Runners that run jobs directly on their machine (#132). A job without an image is for them, and always has tags.
ALTER TABLE jobs ALTER COLUMN image DROP NOT NULL;
ALTER TABLE jobs ADD CONSTRAINT jobs_image_or_tags CHECK (image IS NOT NULL OR cardinality(tags) > 0);

-- What the runner said it is the last time it asked for a job. NULL until it does.
ALTER TABLE runners ADD COLUMN executor TEXT CHECK (executor IN ('docker', 'host'));
