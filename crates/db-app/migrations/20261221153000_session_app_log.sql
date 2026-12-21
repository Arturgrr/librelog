-- Apps that were in front while a meeting recorded, one row per stretch,
-- when the app-and-window log is turned on in Settings (off by default).
-- Times are ISO-8601 UTC. window_title is empty where the platform does not
-- give one. Local to this device. Older builds ignore the table; deleting
-- the meeting deletes its rows with every other session_id table.
CREATE TABLE IF NOT EXISTS session_app_log (
  id            TEXT PRIMARY KEY NOT NULL,
  session_id    TEXT NOT NULL,
  app_name      TEXT NOT NULL DEFAULT '',
  app_id        TEXT NOT NULL DEFAULT '',
  window_title  TEXT NOT NULL DEFAULT '',
  started_at    TEXT NOT NULL,
  ended_at      TEXT NOT NULL,
  CHECK (session_id <> '')
) STRICT;

CREATE INDEX IF NOT EXISTS idx_session_app_log_session
ON session_app_log(session_id, started_at);
