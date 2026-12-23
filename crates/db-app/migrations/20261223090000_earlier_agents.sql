-- Agents set up before connections had a scope read the whole library through
-- `librelog mcp`. In a library that already holds notes, this row keeps them
-- working: an agent that calls in unnamed over stdio starts with its scope
-- (everything except writing and recording), which the person can narrow or
-- turn off in the app. A new library gets no such row.
INSERT INTO agent_connections (id, name, enabled, scope_json, created_at, updated_at)
SELECT 'earlier-agents', 'Agents set up before 0.22', 1,
       '{"all_meetings":true,"folders":[],"tags":[],"annotations":true,"write_notes":false,"control_recording":false}',
       strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE EXISTS (SELECT 1 FROM sessions)
  AND NOT EXISTS (SELECT 1 FROM agent_connections WHERE id = 'earlier-agents');
