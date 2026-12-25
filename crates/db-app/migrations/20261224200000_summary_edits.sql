-- What the chat changed in a summary at the user's request, with the summary
-- before and after, so the change can be shown in the note and undone. Local
-- to this device; older builds ignore the table.
CREATE TABLE IF NOT EXISTS summary_edits (
  id             TEXT PRIMARY KEY NOT NULL,
  session_id     TEXT NOT NULL,
  document_id    TEXT NOT NULL,
  before_body    TEXT NOT NULL,
  after_body     TEXT NOT NULL,
  -- The summary's generation record, so a regenerated summary drops the edit.
  generation     TEXT NOT NULL DEFAULT '',
  status         TEXT NOT NULL DEFAULT 'applied',
  created_at     TEXT NOT NULL,
  updated_at     TEXT NOT NULL,
  CHECK (status IN ('applied', 'kept', 'undone'))
) STRICT;

CREATE INDEX IF NOT EXISTS idx_summary_edits_document
ON summary_edits(document_id, created_at);
