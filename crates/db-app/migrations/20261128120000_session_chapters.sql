-- Live meeting chapters: an opaque JSON document the desktop app writes while
-- a meeting records and after its boundary pass. An empty string means none.
-- Older builds ignore the new column.
ALTER TABLE sessions ADD COLUMN chapters_json TEXT NOT NULL DEFAULT '';
