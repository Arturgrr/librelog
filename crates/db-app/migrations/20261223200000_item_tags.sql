-- Tags on what isn't a note: tasks, captures, dictations and the note
-- templates used by default for a tag. Notes keep theirs in session_tags, and
-- a tag's id is its name in both. A folder can hold tags its notes start with
-- and the template they use. Older builds ignore all of it.
CREATE TABLE IF NOT EXISTS item_tags (
  item_type   TEXT NOT NULL,
  item_id     TEXT NOT NULL,
  tag_id      TEXT NOT NULL,
  created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  PRIMARY KEY (item_type, item_id, tag_id),
  CHECK (item_type <> ''),
  CHECK (item_id <> ''),
  CHECK (tag_id <> '')
) STRICT, WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS idx_item_tags_tag_id
ON item_tags(tag_id);

ALTER TABLE folders ADD COLUMN default_tags_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE folders ADD COLUMN default_template_id TEXT NOT NULL DEFAULT '';

CREATE TRIGGER IF NOT EXISTS item_tags_dictation_deleted
AFTER DELETE ON dictation_history
BEGIN
  DELETE FROM item_tags WHERE item_type = 'dictation' AND item_id = OLD.id;
END;

CREATE TRIGGER IF NOT EXISTS item_tags_task_deleted
AFTER DELETE ON action_items
BEGIN
  DELETE FROM item_tags WHERE item_type = 'task' AND item_id = OLD.id;
END;
