-- What agents propose while a meeting is being recorded: notes, decisions,
-- questions and action items, each stamped with the time into the recording.
-- They stay beside the note until the person adds one to it or dismisses it.
-- Local to this device; older builds ignore the table.
CREATE TABLE IF NOT EXISTS live_agent_items (
  id           TEXT PRIMARY KEY NOT NULL,
  session_id   TEXT NOT NULL,
  kind         TEXT NOT NULL,
  text         TEXT NOT NULL,
  author       TEXT NOT NULL DEFAULT '',
  elapsed_ms   INTEGER NOT NULL DEFAULT 0,
  status       TEXT NOT NULL DEFAULT 'proposed',
  created_at   TEXT NOT NULL,
  updated_at   TEXT NOT NULL,
  CHECK (kind IN ('note', 'decision', 'question', 'action')),
  CHECK (status IN ('proposed', 'added', 'dismissed'))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_live_agent_items_session
ON live_agent_items(session_id, elapsed_ms);
