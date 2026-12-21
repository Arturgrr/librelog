-- Pinned dictations outlive the history's retention and size limit, and each
-- dictation keeps how long transcribing and processing took. Older builds
-- ignore the new columns.
ALTER TABLE dictation_history ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1));
ALTER TABLE dictation_history ADD COLUMN transcribe_ms INTEGER;
ALTER TABLE dictation_history ADD COLUMN refine_ms INTEGER;
