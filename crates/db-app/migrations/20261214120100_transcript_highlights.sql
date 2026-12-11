-- Moments the user marked in a note's transcript, with an optional comment.
-- start_ms and end_ms are on the session's transcript timeline, so a mark
-- stays on its moment when the note is re-transcribed. Local to this device.
-- Older builds ignore the table.
CREATE TABLE IF NOT EXISTS transcript_highlights (
  id          TEXT PRIMARY KEY NOT NULL,
  session_id  TEXT NOT NULL DEFAULT '',
  start_ms    INTEGER NOT NULL DEFAULT 0,
  end_ms      INTEGER NOT NULL DEFAULT 0,
  text        TEXT NOT NULL DEFAULT '',
  comment     TEXT NOT NULL DEFAULT '',
  created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  updated_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_transcript_highlights_session
ON transcript_highlights(session_id, start_ms);
