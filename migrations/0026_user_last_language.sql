-- The language an account last used the interface in, or the one of its invitation or registration until it signs in. The
-- e-mails FerrisGit sends it are written in it, unless the account chose a language of its own (users.language).
ALTER TABLE users
    ADD COLUMN last_language text
        CHECK (last_language IN ('fr', 'en', 'es', 'it', 'de'));
