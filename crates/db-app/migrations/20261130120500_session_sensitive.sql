-- A sensitive meeting keeps no audio, and agents, the CLI and MCP don't see
-- it. Older builds ignore the column.
ALTER TABLE sessions ADD COLUMN sensitive INTEGER NOT NULL DEFAULT 0;
