-- A deleted meeting goes to the Trash: trashed_at holds the same timestamp as
-- deleted_at until it is restored or purged 30 days later. Deletions made
-- before the Trash existed keep a NULL here and stay out of it. Older builds
-- ignore the column and treat a trashed meeting as deleted.
ALTER TABLE sessions ADD COLUMN trashed_at TEXT;
