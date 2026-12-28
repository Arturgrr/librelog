-- Tags and folders are one thing: what was a tag is a folder. Notes keep
-- their other folders in session_extra_folders; tasks, captures, dictations
-- and the note templates used by default for a folder have theirs here. The
-- tag tables stay for older builds, which ignore all of this.
CREATE TABLE IF NOT EXISTS item_folders (
  item_type    TEXT NOT NULL,
  item_id      TEXT NOT NULL,
  folder_path  TEXT NOT NULL,
  created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  PRIMARY KEY (item_type, item_id, folder_path),
  CHECK (item_type <> ''),
  CHECK (item_id <> ''),
  CHECK (folder_path <> '')
) STRICT, WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS idx_item_folders_folder_path
ON item_folders(folder_path);

CREATE TRIGGER IF NOT EXISTS item_folders_dictation_deleted
AFTER DELETE ON dictation_history
BEGIN
  DELETE FROM item_folders WHERE item_type = 'dictation' AND item_id = OLD.id;
END;

CREATE TRIGGER IF NOT EXISTS item_folders_task_deleted
AFTER DELETE ON action_items
BEGIN
  DELETE FROM item_folders WHERE item_type = 'task' AND item_id = OLD.id;
END;

-- The folders a new note in the folder is also filed in, and which of
-- default_tags_json were already turned into them.
ALTER TABLE folders ADD COLUMN default_folders_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE folders ADD COLUMN filed_tags_json TEXT NOT NULL DEFAULT '[]';

-- Where a tag lives now, followed through renames, or when that folder was
-- deleted.
ALTER TABLE tags ADD COLUMN folder_path TEXT;
ALTER TABLE tags ADD COLUMN folder_deleted_at TEXT;

-- When a tag's use was turned into a folder, so it is done once: taking the
-- note out of the folder afterwards is never undone.
ALTER TABLE session_tags ADD COLUMN filed_at TEXT;
ALTER TABLE item_tags ADD COLUMN filed_at TEXT;
