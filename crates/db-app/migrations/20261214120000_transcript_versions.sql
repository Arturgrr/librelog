-- Earlier transcripts of a note, kept when it is re-transcribed or its
-- transcript is cleared, so the user can switch back to one. A version holds
-- the note's transcripts as they were (words, speaker hints, model) in
-- transcripts_json; search, exports and the semantic index never read it.
-- Local to this device. Older builds ignore the table.
CREATE TABLE IF NOT EXISTS transcript_versions (
  id                TEXT PRIMARY KEY NOT NULL,
  session_id        TEXT NOT NULL DEFAULT '',
  reason            TEXT NOT NULL DEFAULT '',
  provider          TEXT NOT NULL DEFAULT '',
  model             TEXT NOT NULL DEFAULT '',
  transcripts_json  TEXT NOT NULL DEFAULT '[]',
  created_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_transcript_versions_session
ON transcript_versions(session_id, created_at);
