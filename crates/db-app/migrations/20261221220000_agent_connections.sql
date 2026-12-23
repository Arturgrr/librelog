-- Agents that use the local MCP (`librelog mcp`), one row per connection,
-- and what each may read. A connection is added the first time an agent
-- calls in, with scope_json NULL: it reads nothing until the person picks
-- folders, tags or all meetings in the app. scope_json is the JSON the CLI
-- and the app share (all_meetings, folders, tags, annotations,
-- write_notes). Times are ISO-8601 UTC. Local to this device; older builds
-- ignore both tables.
CREATE TABLE IF NOT EXISTS agent_connections (
  id               TEXT PRIMARY KEY NOT NULL,
  name             TEXT NOT NULL DEFAULT '',
  enabled          INTEGER NOT NULL DEFAULT 1,
  scope_json       TEXT,
  last_checked_at  TEXT,
  last_used_at     TEXT,
  created_at       TEXT NOT NULL,
  updated_at       TEXT NOT NULL,
  CHECK (id <> '')
) STRICT;

-- What each connection read and wrote, newest last. undo_json says how to
-- put a write back; undone_at is set once the person undid it.
CREATE TABLE IF NOT EXISTS agent_activity (
  id               TEXT PRIMARY KEY NOT NULL,
  connection_id    TEXT NOT NULL,
  connection_name  TEXT NOT NULL DEFAULT '',
  tool             TEXT NOT NULL,
  kind             TEXT NOT NULL,
  target           TEXT,
  summary          TEXT NOT NULL DEFAULT '',
  undo_json        TEXT,
  undone_at        TEXT,
  created_at       TEXT NOT NULL,
  CHECK (kind IN ('read', 'write'))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_agent_activity_created
ON agent_activity(created_at);
CREATE INDEX IF NOT EXISTS idx_agent_activity_connection
ON agent_activity(connection_id, created_at);
