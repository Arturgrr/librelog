-- Search by meaning: vectors of meeting passages, computed on this computer.
-- `vector` holds one signed byte per dimension of a unit vector scaled by
-- 127. `semantic_index_state.generation` is the meeting's
-- `search_index_dirty` generation when it was indexed, so a change shows as
-- a different number. Both tables can be rebuilt from meeting content; older
-- builds ignore them.
CREATE TABLE IF NOT EXISTS semantic_chunks (
  id           INTEGER PRIMARY KEY,
  session_id   TEXT NOT NULL,
  source       TEXT NOT NULL,
  source_id    TEXT NOT NULL DEFAULT '',
  start_ms     INTEGER,
  text         TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  model        TEXT NOT NULL,
  vector       BLOB NOT NULL
);

CREATE INDEX IF NOT EXISTS semantic_chunks_session_id ON semantic_chunks (session_id);

CREATE TABLE IF NOT EXISTS semantic_index_state (
  session_id TEXT PRIMARY KEY NOT NULL,
  model      TEXT NOT NULL,
  generation INTEGER NOT NULL,
  indexed_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
