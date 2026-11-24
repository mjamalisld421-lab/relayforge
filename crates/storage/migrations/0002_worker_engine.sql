ALTER TABLE jobs
    ADD COLUMN cancel_requested_at TIMESTAMPTZ;

CREATE TABLE worker_instances (
    worker_id TEXT PRIMARY KEY CHECK (char_length(worker_id) BETWEEN 1 AND 255),
    queues TEXT[] NOT NULL,
    concurrency INTEGER NOT NULL CHECK (concurrency BETWEEN 1 AND 1024),
    started_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_heartbeat_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    stopped_at TIMESTAMPTZ
);

CREATE INDEX worker_instances_heartbeat_idx
    ON worker_instances (last_heartbeat_at DESC)
    WHERE stopped_at IS NULL;

