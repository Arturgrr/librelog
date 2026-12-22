-- Which space each note belongs to. A note without a row here is personal:
-- it syncs only with the person's own space, when there is one. A note with a
-- row belongs to that team, and nothing personal is ever sent to a team.
-- All of it is local to this device. Older builds ignore these tables.

CREATE TABLE IF NOT EXISTS team_spaces (
  space_id       TEXT PRIMARY KEY NOT NULL,
  connection_id  TEXT NOT NULL,
  name           TEXT NOT NULL DEFAULT '',
  role           TEXT NOT NULL DEFAULT 'viewer',
  member_count   INTEGER NOT NULL DEFAULT 1,
  -- The folder that holds the team's notes in this library.
  root_folder    TEXT NOT NULL UNIQUE,
  -- 'team' uses the team server's models for the team's notes, 'own' the
  -- ones chosen in Settings.
  models         TEXT NOT NULL DEFAULT 'team',
  cursor         INTEGER NOT NULL DEFAULT 0,
  last_sync_at   INTEGER,
  last_error     TEXT,
  created_at     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  CHECK (space_id <> ''),
  CHECK (root_folder <> '')
) STRICT;

-- Kept after the team or the note is gone, so what was the team's is never
-- taken for a personal note.
CREATE TABLE IF NOT EXISTS session_spaces (
  session_id  TEXT PRIMARY KEY NOT NULL,
  space_id    TEXT NOT NULL,
  -- 1 while the note waits on this device: a recording runs, or it was just made.
  held        INTEGER NOT NULL DEFAULT 1,
  created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  CHECK (session_id <> ''),
  CHECK (space_id <> '')
) STRICT, WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS idx_session_spaces_space_id ON session_spaces(space_id);

-- Rows a team's server has, so their deletion reaches that team and no other.
CREATE TABLE IF NOT EXISTS space_rows (
  table_name  TEXT NOT NULL,
  row_id      TEXT NOT NULL,
  space_id    TEXT NOT NULL,
  PRIMARY KEY (table_name, row_id)
) STRICT, WITHOUT ROWID;

-- Rows to delete from the personal space, because their note moved to a team.
CREATE TABLE IF NOT EXISTS space_retractions (
  table_name  TEXT NOT NULL,
  row_id      TEXT NOT NULL,
  PRIMARY KEY (table_name, row_id)
) STRICT, WITHOUT ROWID;

-- A note made in a team's folder is the team's. Rows a sync writes are not
-- judged by their folder: the sync says whose they are.
CREATE TRIGGER IF NOT EXISTS note_space_from_folder
AFTER INSERT ON sessions
WHEN NEW.folder_path <> '' AND NOT EXISTS (
  SELECT 1 FROM e2ee_apply_guard
  WHERE workspace_id = NEW.workspace_id AND table_name = 'sessions' AND row_id = NEW.id
)
BEGIN
  INSERT OR IGNORE INTO session_spaces (session_id, space_id)
  SELECT NEW.id, team.space_id FROM team_spaces AS team
  WHERE NEW.folder_path = team.root_folder
    OR substr(NEW.folder_path, 1, length(team.root_folder) + 1) = team.root_folder || '/';
END;

-- Whoever moves a note (a screen, an automation, an agent), it never crosses
-- between personal and a team by a change of folder alone.
CREATE TRIGGER IF NOT EXISTS note_space_keeps_personal_out
BEFORE UPDATE OF folder_path ON sessions
WHEN NEW.folder_path <> OLD.folder_path AND EXISTS (
  SELECT 1 FROM team_spaces AS team
  WHERE (NEW.folder_path = team.root_folder
      OR substr(NEW.folder_path, 1, length(team.root_folder) + 1) = team.root_folder || '/')
    AND NOT EXISTS (
      SELECT 1 FROM session_spaces AS home
      WHERE home.session_id = NEW.id AND home.space_id = team.space_id
    )
)
BEGIN
  SELECT RAISE(ABORT, 'note_belongs_to_another_space');
END;

CREATE TRIGGER IF NOT EXISTS note_space_keeps_team_in
BEFORE UPDATE OF folder_path ON sessions
WHEN NEW.folder_path <> OLD.folder_path AND NEW.folder_path <> '' AND EXISTS (
  SELECT 1 FROM session_spaces AS home
  JOIN team_spaces AS team ON team.space_id = home.space_id
  WHERE home.session_id = NEW.id
    AND NEW.folder_path <> team.root_folder
    AND substr(NEW.folder_path, 1, length(team.root_folder) + 1) <> team.root_folder || '/'
)
BEGIN
  SELECT RAISE(ABORT, 'note_belongs_to_another_space');
END;

-- Taken out of its folder, as when that folder is deleted, a team's note goes
-- to the team's own folder rather than among the personal ones.
CREATE TRIGGER IF NOT EXISTS note_space_returns_team
AFTER UPDATE OF folder_path ON sessions
WHEN NEW.folder_path = '' AND EXISTS (
  SELECT 1 FROM session_spaces AS home
  JOIN team_spaces AS team ON team.space_id = home.space_id
  WHERE home.session_id = NEW.id
)
BEGIN
  UPDATE sessions SET folder_path = (
    SELECT team.root_folder FROM session_spaces AS home
    JOIN team_spaces AS team ON team.space_id = home.space_id
    WHERE home.session_id = NEW.id
  )
  WHERE id = NEW.id;
END;

-- Renaming a team's folder, or one above it, keeps it the team's.
CREATE TRIGGER IF NOT EXISTS team_folder_renamed
AFTER UPDATE OF path ON folders
WHEN NEW.path <> OLD.path AND NEW.path <> '' AND OLD.path <> ''
BEGIN
  UPDATE team_spaces
  SET root_folder = NEW.path || substr(root_folder, length(OLD.path) + 1)
  WHERE root_folder = OLD.path
    OR substr(root_folder, 1, length(OLD.path) + 1) = OLD.path || '/';
END;

CREATE TRIGGER IF NOT EXISTS team_folder_stays
BEFORE UPDATE OF deleted_at ON folders
WHEN NEW.deleted_at IS NOT NULL AND OLD.deleted_at IS NULL
  AND EXISTS (SELECT 1 FROM team_spaces WHERE root_folder = OLD.path)
BEGIN
  SELECT RAISE(ABORT, 'team_folder_in_use');
END;
