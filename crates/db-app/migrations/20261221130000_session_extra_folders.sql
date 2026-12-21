-- Folders a meeting is also filed in, besides sessions.folder_path. The
-- recording stays in its first folder on disk and folder_path stays the
-- meeting's main folder, so older builds keep working and simply show it in
-- that one folder. Local to this device. Older builds ignore the table.
CREATE TABLE IF NOT EXISTS session_extra_folders (
  session_id   TEXT NOT NULL,
  folder_path  TEXT NOT NULL,
  created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  PRIMARY KEY (session_id, folder_path),
  CHECK (session_id <> ''),
  CHECK (folder_path <> '')
) STRICT, WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS idx_session_extra_folders_folder_path
ON session_extra_folders(folder_path);
