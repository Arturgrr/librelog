-- Action items extracted from a meeting summary keep the owner's name when it
-- matches no contact, and the transcript time they come from (NULL when
-- unknown). A meeting can continue an earlier one: follow_up_of holds that
-- meeting's id, or '' for none. Older builds ignore the new columns.
ALTER TABLE action_items ADD COLUMN assignee_name TEXT NOT NULL DEFAULT '';
ALTER TABLE action_items ADD COLUMN source_ms INTEGER;
ALTER TABLE sessions ADD COLUMN follow_up_of TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_sessions_follow_up_of
ON sessions(follow_up_of)
WHERE follow_up_of <> '';
