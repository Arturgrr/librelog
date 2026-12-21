-- When a chat was archived: it leaves the chat list but keeps its messages,
-- and coming back to it clears the mark. Older builds ignore the column and
-- show archived chats as before.
ALTER TABLE chat_groups ADD COLUMN archived_at TEXT;
