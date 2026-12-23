-- Portable across SQLite and Postgres: TEXT ids, BIGINT times in Unix
-- milliseconds, BIGINT 0/1 for flags, JSON kept as TEXT.

CREATE TABLE settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE users (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  email TEXT UNIQUE,
  role TEXT NOT NULL,
  quota_bytes BIGINT,
  identity_public_key TEXT,
  disabled BIGINT NOT NULL DEFAULT 0,
  created_at BIGINT NOT NULL
);

CREATE TABLE devices (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  name TEXT NOT NULL,
  platform TEXT NOT NULL,
  public_key TEXT,
  token_hash TEXT NOT NULL UNIQUE,
  created_at BIGINT NOT NULL,
  last_seen_at BIGINT,
  revoked_at BIGINT
);
CREATE INDEX devices_user ON devices (user_id);

CREATE TABLE pairing_codes (
  code_hash TEXT PRIMARY KEY,
  user_id TEXT,
  new_user_role TEXT,
  quota_bytes BIGINT,
  created_by TEXT,
  created_at BIGINT NOT NULL,
  expires_at BIGINT NOT NULL,
  used_at BIGINT
);

CREATE TABLE api_tokens (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  name TEXT NOT NULL,
  token_hash TEXT NOT NULL UNIQUE,
  scopes TEXT NOT NULL,
  client_id TEXT,
  refresh_hash TEXT UNIQUE,
  created_at BIGINT NOT NULL,
  last_used_at BIGINT,
  expires_at BIGINT,
  revoked_at BIGINT
);
CREATE INDEX api_tokens_user ON api_tokens (user_id);

CREATE TABLE oauth_clients (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  redirect_uris TEXT NOT NULL,
  user_id TEXT,
  created_at BIGINT NOT NULL,
  revoked_at BIGINT
);

CREATE TABLE oauth_requests (
  id TEXT PRIMARY KEY,
  client_id TEXT NOT NULL,
  redirect_uri TEXT NOT NULL,
  state TEXT,
  code_challenge TEXT NOT NULL,
  scopes TEXT NOT NULL,
  user_code TEXT NOT NULL,
  status TEXT NOT NULL,
  user_id TEXT,
  granted_scopes TEXT,
  code_hash TEXT UNIQUE,
  created_at BIGINT NOT NULL,
  expires_at BIGINT NOT NULL
);
CREATE INDEX oauth_requests_user_code ON oauth_requests (user_code);

CREATE TABLE spaces (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  owner_user_id TEXT NOT NULL,
  encrypted BIGINT NOT NULL,
  processing_allowed BIGINT NOT NULL DEFAULT 0,
  key_id TEXT,
  head_seq BIGINT NOT NULL DEFAULT 0,
  created_at BIGINT NOT NULL,
  deleted_at BIGINT
);

CREATE TABLE space_members (
  space_id TEXT NOT NULL,
  user_id TEXT NOT NULL,
  role TEXT NOT NULL,
  joined_at BIGINT NOT NULL,
  PRIMARY KEY (space_id, user_id)
);
CREATE INDEX space_members_user ON space_members (user_id);

CREATE TABLE invitations (
  id TEXT PRIMARY KEY,
  space_id TEXT NOT NULL,
  token_hash TEXT NOT NULL UNIQUE,
  email TEXT,
  role TEXT NOT NULL,
  created_by TEXT NOT NULL,
  created_at BIGINT NOT NULL,
  expires_at BIGINT NOT NULL,
  accepted_at BIGINT,
  accepted_by TEXT,
  revoked_at BIGINT
);

CREATE TABLE key_grants (
  space_id TEXT NOT NULL,
  user_id TEXT NOT NULL,
  key_id TEXT NOT NULL,
  grant_json TEXT NOT NULL,
  created_at BIGINT NOT NULL,
  retired_at BIGINT,
  PRIMARY KEY (space_id, user_id, key_id)
);

CREATE TABLE resource_shares (
  id TEXT PRIMARY KEY,
  space_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  resource_id TEXT NOT NULL,
  user_id TEXT NOT NULL,
  permission TEXT NOT NULL,
  created_by TEXT NOT NULL,
  created_at BIGINT NOT NULL,
  UNIQUE (space_id, kind, resource_id, user_id)
);

CREATE TABLE changes (
  space_id TEXT NOT NULL,
  seq BIGINT NOT NULL,
  record_id TEXT NOT NULL,
  table_name TEXT,
  row_id TEXT,
  deleted BIGINT NOT NULL,
  payload TEXT NOT NULL,
  device_id TEXT,
  edited_at BIGINT NOT NULL,
  created_at BIGINT NOT NULL,
  PRIMARY KEY (space_id, seq)
);
CREATE INDEX changes_record ON changes (space_id, record_id, seq);

CREATE TABLE records (
  space_id TEXT NOT NULL,
  record_id TEXT NOT NULL,
  seq BIGINT NOT NULL,
  deleted BIGINT NOT NULL,
  PRIMARY KEY (space_id, record_id)
);
CREATE INDEX records_seq ON records (space_id, seq);

CREATE TABLE files (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  space_id TEXT,
  kind TEXT NOT NULL,
  name TEXT NOT NULL,
  mime TEXT NOT NULL,
  size_bytes BIGINT NOT NULL,
  sha256 TEXT,
  encrypted BIGINT NOT NULL,
  status TEXT NOT NULL,
  part_size BIGINT NOT NULL,
  created_at BIGINT NOT NULL,
  completed_at BIGINT,
  expires_at BIGINT
);
CREATE INDEX files_user ON files (user_id);

CREATE TABLE file_parts (
  file_id TEXT NOT NULL,
  part BIGINT NOT NULL,
  size_bytes BIGINT NOT NULL,
  PRIMARY KEY (file_id, part)
);

CREATE TABLE jobs (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  space_id TEXT,
  kind TEXT NOT NULL,
  status TEXT NOT NULL,
  priority BIGINT NOT NULL,
  file_id TEXT,
  input TEXT NOT NULL,
  result TEXT,
  error TEXT,
  progress DOUBLE PRECISION,
  executor TEXT,
  ephemeral BIGINT NOT NULL DEFAULT 0,
  publication_id TEXT,
  compute_ms BIGINT NOT NULL DEFAULT 0,
  created_at BIGINT NOT NULL,
  started_at BIGINT,
  finished_at BIGINT
);
CREATE INDEX jobs_queue ON jobs (status, priority, created_at);
CREATE INDEX jobs_user ON jobs (user_id, created_at);

CREATE TABLE publications (
  id TEXT PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE,
  user_id TEXT NOT NULL,
  space_id TEXT,
  kind TEXT NOT NULL,
  status TEXT NOT NULL,
  source_file_id TEXT,
  mime TEXT NOT NULL,
  title TEXT,
  summary TEXT,
  chapters TEXT NOT NULL DEFAULT '[]',
  transcript TEXT,
  size_bytes BIGINT NOT NULL DEFAULT 0,
  duration_ms BIGINT,
  has_hls BIGINT NOT NULL DEFAULT 0,
  has_captions BIGINT NOT NULL DEFAULT 0,
  has_poster BIGINT NOT NULL DEFAULT 0,
  password_hash TEXT,
  expires_at BIGINT,
  max_views BIGINT,
  allow_download BIGINT NOT NULL DEFAULT 1,
  allow_comments BIGINT NOT NULL DEFAULT 1,
  enrich BIGINT NOT NULL DEFAULT 1,
  error TEXT,
  revoked_at BIGINT,
  created_at BIGINT NOT NULL
);
CREATE INDEX publications_user ON publications (user_id, created_at);

CREATE TABLE publication_views (
  publication_id TEXT NOT NULL,
  visitor TEXT NOT NULL,
  day BIGINT NOT NULL,
  PRIMARY KEY (publication_id, visitor, day)
);

CREATE TABLE comments (
  id TEXT PRIMARY KEY,
  target TEXT NOT NULL,
  target_id TEXT NOT NULL,
  space_id TEXT,
  author_name TEXT NOT NULL,
  author_user_id TEXT,
  at_ms BIGINT,
  body TEXT NOT NULL,
  created_at BIGINT NOT NULL,
  resolved BIGINT NOT NULL DEFAULT 0
);
CREATE INDEX comments_target ON comments (target, target_id, created_at);

CREATE TABLE reports (
  id TEXT PRIMARY KEY,
  publication_id TEXT NOT NULL,
  reason TEXT NOT NULL,
  details TEXT,
  reporter_email TEXT,
  status TEXT NOT NULL,
  created_at BIGINT NOT NULL,
  resolved_at BIGINT
);

CREATE TABLE webhooks (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  space_id TEXT,
  url TEXT NOT NULL,
  secret TEXT NOT NULL,
  events TEXT NOT NULL,
  enabled BIGINT NOT NULL DEFAULT 1,
  created_at BIGINT NOT NULL,
  last_delivery_at BIGINT,
  last_error TEXT
);

CREATE TABLE webhook_deliveries (
  id TEXT PRIMARY KEY,
  webhook_id TEXT NOT NULL,
  event TEXT NOT NULL,
  payload TEXT NOT NULL,
  status BIGINT,
  attempts BIGINT NOT NULL DEFAULT 0,
  next_attempt_at BIGINT,
  delivered_at BIGINT,
  last_error TEXT,
  created_at BIGINT NOT NULL
);
CREATE INDEX webhook_deliveries_due ON webhook_deliveries (next_attempt_at);

CREATE TABLE destinations (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  space_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  name TEXT NOT NULL,
  config TEXT NOT NULL,
  feed_token TEXT UNIQUE,
  enabled BIGINT NOT NULL DEFAULT 1,
  state TEXT NOT NULL DEFAULT '{}',
  created_at BIGINT NOT NULL,
  last_run_at BIGINT,
  last_error TEXT
);

CREATE TABLE live_updates (
  doc_id TEXT NOT NULL,
  space_id TEXT NOT NULL,
  seq BIGINT NOT NULL,
  update_b64 TEXT NOT NULL,
  device_id TEXT,
  created_at BIGINT NOT NULL,
  PRIMARY KEY (doc_id, seq)
);

CREATE TABLE server_errors (
  id TEXT PRIMARY KEY,
  at BIGINT NOT NULL,
  source TEXT NOT NULL,
  message TEXT NOT NULL
);

CREATE TABLE login_codes (
  email TEXT PRIMARY KEY,
  code_hash TEXT NOT NULL,
  attempts BIGINT NOT NULL DEFAULT 0,
  expires_at BIGINT NOT NULL
);

CREATE TABLE subscriptions (
  user_id TEXT PRIMARY KEY,
  plan TEXT NOT NULL,
  status TEXT NOT NULL,
  customer_id TEXT,
  subscription_id TEXT,
  current_period_end BIGINT,
  cancel_at_period_end BIGINT NOT NULL DEFAULT 0,
  updated_at BIGINT NOT NULL
);

CREATE TABLE custom_domains (
  user_id TEXT PRIMARY KEY,
  domain TEXT NOT NULL UNIQUE,
  token TEXT NOT NULL,
  verified BIGINT NOT NULL DEFAULT 0,
  brand_name TEXT,
  brand_color TEXT
);
