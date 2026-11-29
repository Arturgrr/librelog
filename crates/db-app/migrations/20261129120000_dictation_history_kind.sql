-- What made each dictation: 'raw' for Dictate without processing, which
-- types the transcript as heard. Older builds ignore the new column.
ALTER TABLE dictation_history ADD COLUMN kind TEXT NOT NULL DEFAULT 'dictation';
