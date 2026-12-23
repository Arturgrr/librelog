-- 0.25: files that belong to a meeting or annotation, per-space upload
-- choices, members-only links, MCP scopes and history, annotations, billing
-- without a free plan, extra minutes and backups.

ALTER TABLE files ADD COLUMN parent_id TEXT;
CREATE INDEX files_parent ON files (parent_id);

ALTER TABLE spaces ADD COLUMN upload_recordings BIGINT NOT NULL DEFAULT 0;
ALTER TABLE spaces ADD COLUMN upload_attachments BIGINT NOT NULL DEFAULT 0;
-- A team space takes members; any other holds one person's library.
ALTER TABLE spaces ADD COLUMN team BIGINT NOT NULL DEFAULT 0;
UPDATE spaces SET team = 1 WHERE (SELECT COUNT(*) FROM space_members m WHERE m.space_id = spaces.id) > 1;

ALTER TABLE publications ADD COLUMN audience TEXT NOT NULL DEFAULT 'anyone';
-- A link made from a recording already on the server leaves that recording alone.
ALTER TABLE publications ADD COLUMN keep_source BIGINT NOT NULL DEFAULT 0;

ALTER TABLE oauth_requests ADD COLUMN scope TEXT;

CREATE TABLE mcp_grants (
  user_id TEXT NOT NULL,
  client_id TEXT NOT NULL,
  enabled BIGINT NOT NULL DEFAULT 1,
  scope TEXT,
  last_checked_at BIGINT,
  updated_at BIGINT NOT NULL,
  PRIMARY KEY (user_id, client_id)
);

-- Which private data agents get labels for instead; without a row, the kinds
-- the app hides until the person chooses.
CREATE TABLE mcp_privacy (
  user_id TEXT PRIMARY KEY,
  hide TEXT NOT NULL,
  updated_at BIGINT NOT NULL
);

CREATE TABLE mcp_activity (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  client_id TEXT,
  client_name TEXT NOT NULL,
  tool TEXT NOT NULL,
  kind TEXT NOT NULL,
  space_id TEXT,
  target TEXT,
  summary TEXT NOT NULL,
  undo TEXT,
  undone_at BIGINT,
  created_at BIGINT NOT NULL
);
CREATE INDEX mcp_activity_user ON mcp_activity (user_id, created_at);

CREATE TABLE annotations (
  id TEXT PRIMARY KEY,
  space_id TEXT NOT NULL,
  user_id TEXT NOT NULL,
  manifest TEXT NOT NULL,
  summary TEXT NOT NULL,
  narration TEXT NOT NULL,
  app TEXT,
  window_title TEXT,
  duration_ms BIGINT NOT NULL DEFAULT 0,
  created_at BIGINT NOT NULL,
  uploaded_at BIGINT NOT NULL,
  updated_at BIGINT NOT NULL,
  status TEXT NOT NULL DEFAULT 'open',
  resolved_at BIGINT,
  resolved_by TEXT,
  deleted_at BIGINT
);
CREATE INDEX annotations_space ON annotations (space_id, created_at);

CREATE TABLE annotation_replies (
  id TEXT PRIMARY KEY,
  annotation_id TEXT NOT NULL,
  user_id TEXT,
  client_id TEXT,
  author_name TEXT NOT NULL,
  body TEXT NOT NULL,
  link TEXT,
  created_at BIGINT NOT NULL,
  deleted_at BIGINT
);
CREATE INDEX annotation_replies_annotation ON annotation_replies (annotation_id, created_at);

ALTER TABLE subscriptions ADD COLUMN grace_until BIGINT;
ALTER TABLE subscriptions ADD COLUMN checkout_id TEXT;

CREATE TABLE minute_purchases (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  pack_id TEXT NOT NULL,
  minutes BIGINT NOT NULL,
  month TEXT NOT NULL,
  status TEXT NOT NULL,
  checkout_id TEXT,
  payment_id TEXT,
  created_at BIGINT NOT NULL,
  paid_at BIGINT
);
CREATE INDEX minute_purchases_user ON minute_purchases (user_id, month);

CREATE TABLE backups (
  id TEXT PRIMARY KEY,
  created_at BIGINT NOT NULL,
  size_bytes BIGINT NOT NULL,
  files BIGINT NOT NULL,
  status TEXT NOT NULL,
  error TEXT
);
