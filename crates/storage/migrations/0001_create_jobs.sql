CREATE TYPE job_status AS ENUM (
    'QUEUED',
    'RUNNING',
    'RETRY_SCHEDULED',
    'SUCCEEDED',
    'DEAD_LETTER',
    'CANCELLED'
);

CREATE TYPE job_attempt_status AS ENUM (
    'RUNNING',
    'SUCCEEDED',
    'FAILED',
    'TIMED_OUT',
    'LEASE_EXPIRED',
    'CANCELLED'
);

CREATE TABLE jobs (
    id UUID PRIMARY KEY,
    job_type TEXT NOT NULL CHECK (char_length(job_type) BETWEEN 1 AND 100),
    queue_name TEXT NOT NULL CHECK (char_length(queue_name) BETWEEN 1 AND 100),
    payload JSONB NOT NULL,
    priority SMALLINT NOT NULL DEFAULT 0 CHECK (priority BETWEEN -100 AND 100),
    scheduled_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    status job_status NOT NULL DEFAULT 'QUEUED',
    attempt_count INTEGER NOT NULL DEFAULT 0 CHECK (attempt_count >= 0),
    max_attempts INTEGER NOT NULL DEFAULT 3 CHECK (max_attempts BETWEEN 1 AND 100),
    lease_owner TEXT,
    lease_expires_at TIMESTAMPTZ,
    fencing_token BIGINT NOT NULL DEFAULT 0 CHECK (fencing_token >= 0),
    idempotency_key TEXT CHECK (
        idempotency_key IS NULL OR char_length(idempotency_key) BETWEEN 1 AND 255
    ),
    request_fingerprint BYTEA,
    result JSONB,
    error_code TEXT,
    error_message TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT jobs_attempt_bounds CHECK (attempt_count <= max_attempts),
    CONSTRAINT jobs_idempotency_pair CHECK (
        (idempotency_key IS NULL) = (request_fingerprint IS NULL)
    ),
    CONSTRAINT jobs_lease_pair CHECK (
        (lease_owner IS NULL) = (lease_expires_at IS NULL)
    ),
    CONSTRAINT jobs_running_has_lease CHECK (
        status <> 'RUNNING' OR (lease_owner IS NOT NULL AND lease_expires_at IS NOT NULL)
    )
);

CREATE UNIQUE INDEX jobs_idempotency_key_unique
    ON jobs (idempotency_key)
    WHERE idempotency_key IS NOT NULL;

CREATE INDEX jobs_claimable_idx
    ON jobs (queue_name, priority DESC, scheduled_at ASC, created_at ASC, id ASC)
    WHERE status IN ('QUEUED', 'RETRY_SCHEDULED');

CREATE INDEX jobs_status_created_idx
    ON jobs (status, created_at DESC, id DESC);

CREATE TABLE job_attempts (
    id UUID PRIMARY KEY,
    job_id UUID NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    attempt_number INTEGER NOT NULL CHECK (attempt_number > 0),
    worker_id TEXT NOT NULL CHECK (char_length(worker_id) BETWEEN 1 AND 255),
    fencing_token BIGINT NOT NULL CHECK (fencing_token > 0),
    status job_attempt_status NOT NULL DEFAULT 'RUNNING',
    started_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    finished_at TIMESTAMPTZ,
    result JSONB,
    error_code TEXT,
    error_message TEXT,
    CONSTRAINT job_attempts_unique_number UNIQUE (job_id, attempt_number),
    CONSTRAINT job_attempts_unique_fence UNIQUE (job_id, fencing_token),
    CONSTRAINT job_attempts_completion_time CHECK (
        (status = 'RUNNING' AND finished_at IS NULL)
        OR (status <> 'RUNNING' AND finished_at IS NOT NULL)
    )
);

CREATE INDEX job_attempts_job_started_idx
    ON job_attempts (job_id, started_at DESC);

CREATE FUNCTION set_updated_at() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    NEW.updated_at = CURRENT_TIMESTAMP;
    RETURN NEW;
END;
$$;

CREATE TRIGGER jobs_set_updated_at
BEFORE UPDATE ON jobs
FOR EACH ROW EXECUTE FUNCTION set_updated_at();

