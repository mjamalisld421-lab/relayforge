CREATE TYPE webhook_delivery_status AS ENUM (
    'PENDING',
    'RETRY_SCHEDULED',
    'DELIVERED',
    'DEAD_LETTER'
);

CREATE TABLE webhook_endpoints (
    id UUID PRIMARY KEY,
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    url TEXT NOT NULL CHECK (char_length(url) BETWEEN 1 AND 2048),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    event_types TEXT[] NOT NULL CHECK (cardinality(event_types) BETWEEN 1 AND 100),
    encrypted_secret BYTEA NOT NULL,
    secret_nonce BYTEA NOT NULL CHECK (octet_length(secret_nonce) = 12),
    secret_version INTEGER NOT NULL DEFAULT 1 CHECK (secret_version > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    archived_at TIMESTAMPTZ
);

CREATE INDEX webhook_endpoints_active_idx
    ON webhook_endpoints (enabled, created_at DESC)
    WHERE archived_at IS NULL;

CREATE TABLE webhook_events (
    id UUID PRIMARY KEY,
    event_id TEXT NOT NULL UNIQUE CHECK (char_length(event_id) BETWEEN 1 AND 255),
    event_type TEXT NOT NULL CHECK (char_length(event_type) BETWEEN 1 AND 150),
    data JSONB NOT NULL,
    payload_bytes BYTEA NOT NULL CHECK (octet_length(payload_bytes) <= 1048576),
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE webhook_deliveries (
    id UUID PRIMARY KEY,
    event_id UUID NOT NULL REFERENCES webhook_events(id) ON DELETE CASCADE,
    endpoint_id UUID NOT NULL REFERENCES webhook_endpoints(id),
    job_id UUID NOT NULL UNIQUE REFERENCES jobs(id),
    status webhook_delivery_status NOT NULL DEFAULT 'PENDING',
    attempt_count INTEGER NOT NULL DEFAULT 0 CHECK (attempt_count >= 0),
    last_status_code INTEGER CHECK (last_status_code BETWEEN 100 AND 599),
    last_error TEXT,
    delivered_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT webhook_delivery_success_time CHECK (
        (status = 'DELIVERED' AND delivered_at IS NOT NULL)
        OR (status <> 'DELIVERED' AND delivered_at IS NULL)
    )
);

CREATE INDEX webhook_deliveries_status_created_idx
    ON webhook_deliveries (status, created_at DESC, id DESC);
CREATE INDEX webhook_deliveries_endpoint_created_idx
    ON webhook_deliveries (endpoint_id, created_at DESC, id DESC);
CREATE INDEX webhook_deliveries_event_idx
    ON webhook_deliveries (event_id);

CREATE TABLE webhook_delivery_attempts (
    id UUID PRIMARY KEY,
    delivery_id UUID NOT NULL REFERENCES webhook_deliveries(id) ON DELETE CASCADE,
    attempt_number INTEGER NOT NULL CHECK (attempt_number > 0),
    status_code INTEGER CHECK (status_code BETWEEN 100 AND 599),
    succeeded BOOLEAN NOT NULL,
    retryable BOOLEAN NOT NULL,
    response_body TEXT,
    error_message TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (delivery_id, attempt_number)
);

CREATE INDEX webhook_delivery_attempts_delivery_idx
    ON webhook_delivery_attempts (delivery_id, attempt_number);

CREATE TRIGGER webhook_endpoints_set_updated_at
BEFORE UPDATE ON webhook_endpoints
FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE TRIGGER webhook_deliveries_set_updated_at
BEFORE UPDATE ON webhook_deliveries
FOR EACH ROW EXECUTE FUNCTION set_updated_at();
