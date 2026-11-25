CREATE TYPE workspace_role AS ENUM ('OWNER', 'ADMIN', 'DEVELOPER', 'VIEWER');

CREATE TABLE users (
    id UUID PRIMARY KEY,
    email TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    display_name TEXT NOT NULL CHECK (char_length(display_name) BETWEEN 1 AND 100),
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    disabled_at TIMESTAMPTZ
);
CREATE UNIQUE INDEX users_email_unique ON users (lower(email));

CREATE TABLE workspaces (
    id UUID PRIMARY KEY,
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    slug TEXT NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9][a-z0-9-]{1,62}[a-z0-9]$'),
    job_limit_per_day INTEGER NOT NULL DEFAULT 10000 CHECK (job_limit_per_day BETWEEN 1 AND 1000000),
    max_active_jobs INTEGER NOT NULL DEFAULT 1000 CHECK (max_active_jobs BETWEEN 1 AND 100000),
    webhook_limit_per_day INTEGER NOT NULL DEFAULT 10000 CHECK (webhook_limit_per_day BETWEEN 1 AND 1000000),
    replay_limit_per_day INTEGER NOT NULL DEFAULT 1000 CHECK (replay_limit_per_day BETWEEN 1 AND 100000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    archived_at TIMESTAMPTZ
);

CREATE TABLE workspace_memberships (
    workspace_id UUID NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role workspace_role NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (workspace_id, user_id)
);
CREATE INDEX workspace_memberships_user_idx ON workspace_memberships (user_id, workspace_id);

CREATE TABLE sessions (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash BYTEA NOT NULL UNIQUE,
    csrf_token_hash BYTEA NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    revoked_at TIMESTAMPTZ
);
CREATE INDEX sessions_active_idx ON sessions (expires_at) WHERE revoked_at IS NULL;

CREATE TABLE api_keys (
    id UUID PRIMARY KEY,
    workspace_id UUID NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    created_by UUID NOT NULL REFERENCES users(id),
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    key_prefix TEXT NOT NULL UNIQUE,
    key_hash BYTEA NOT NULL UNIQUE,
    scopes TEXT[] NOT NULL CHECK (cardinality(scopes) BETWEEN 1 AND 20),
    expires_at TIMESTAMPTZ,
    last_used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    revoked_at TIMESTAMPTZ
);
CREATE INDEX api_keys_workspace_idx ON api_keys (workspace_id, created_at DESC);

CREATE TABLE audit_logs (
    id UUID PRIMARY KEY,
    workspace_id UUID REFERENCES workspaces(id) ON DELETE SET NULL,
    actor_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    actor_api_key_id UUID REFERENCES api_keys(id) ON DELETE SET NULL,
    action TEXT NOT NULL CHECK (char_length(action) BETWEEN 1 AND 100),
    resource_type TEXT NOT NULL CHECK (char_length(resource_type) BETWEEN 1 AND 100),
    resource_id TEXT,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX audit_logs_workspace_created_idx ON audit_logs (workspace_id, created_at DESC);

CREATE TABLE rate_limit_windows (
    subject_type TEXT NOT NULL,
    subject_id TEXT NOT NULL,
    window_started_at TIMESTAMPTZ NOT NULL,
    request_count INTEGER NOT NULL CHECK (request_count > 0),
    PRIMARY KEY (subject_type, subject_id, window_started_at)
);

-- Existing records remain inaccessible until an operator explicitly adopts the
-- locked legacy workspace. They are not assigned to an arbitrary user.
INSERT INTO workspaces (id, name, slug)
VALUES ('00000000-0000-0000-0000-000000000001', 'Legacy unowned data', 'legacy-unowned');

ALTER TABLE jobs ADD COLUMN workspace_id UUID REFERENCES workspaces(id);
UPDATE jobs SET workspace_id = '00000000-0000-0000-0000-000000000001';
ALTER TABLE jobs ALTER COLUMN workspace_id SET NOT NULL;
DROP INDEX jobs_idempotency_key_unique;
CREATE UNIQUE INDEX jobs_workspace_idempotency_unique
    ON jobs (workspace_id, idempotency_key) WHERE idempotency_key IS NOT NULL;
CREATE INDEX jobs_workspace_created_idx ON jobs (workspace_id, created_at DESC, id DESC);

ALTER TABLE webhook_endpoints ADD COLUMN workspace_id UUID REFERENCES workspaces(id);
UPDATE webhook_endpoints SET workspace_id = '00000000-0000-0000-0000-000000000001';
ALTER TABLE webhook_endpoints ALTER COLUMN workspace_id SET NOT NULL;
CREATE INDEX webhook_endpoints_workspace_idx ON webhook_endpoints (workspace_id, created_at DESC);

ALTER TABLE webhook_events ADD COLUMN workspace_id UUID REFERENCES workspaces(id);
UPDATE webhook_events SET workspace_id = '00000000-0000-0000-0000-000000000001';
ALTER TABLE webhook_events ALTER COLUMN workspace_id SET NOT NULL;
ALTER TABLE webhook_events DROP CONSTRAINT webhook_events_event_id_key;
CREATE UNIQUE INDEX webhook_events_workspace_event_unique ON webhook_events (workspace_id, event_id);
CREATE INDEX webhook_events_workspace_created_idx ON webhook_events (workspace_id, created_at DESC);

ALTER TABLE webhook_deliveries ADD COLUMN workspace_id UUID REFERENCES workspaces(id);
UPDATE webhook_deliveries SET workspace_id = '00000000-0000-0000-0000-000000000001';
ALTER TABLE webhook_deliveries ALTER COLUMN workspace_id SET NOT NULL;
CREATE INDEX webhook_deliveries_workspace_created_idx ON webhook_deliveries (workspace_id, created_at DESC, id DESC);
