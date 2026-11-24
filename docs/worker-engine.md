# Worker engine

## Claiming

Workers select eligible rows ordered by priority, schedule, creation time, and ID using `FOR UPDATE SKIP LOCKED`. The selected row is updated to `RUNNING`, its attempt counter and fencing token increment, and a `job_attempts` row is inserted in the same short transaction. No row lock is held during handler execution.

```text
Worker A/B -> BEGIN
           -> SELECT candidate FOR UPDATE SKIP LOCKED
           -> UPDATE job lease + increment fencing token
           -> INSERT durable attempt
           -> COMMIT
           -> execute handler outside transaction
```

## Leases and fencing

An active job carries `lease_owner`, `lease_expires_at`, and a monotonically increasing `fencing_token`. Renew, completion, failure, and cancellation updates require the current worker ID and token. If an expired attempt is reclaimed, the new token makes every late update from the old worker stale.

Recovery locks expired jobs with `SKIP LOCKED`, closes their attempts as `LEASE_EXPIRED`, and moves jobs to `RETRY_SCHEDULED` or `DEAD_LETTER`. Multiple workers can safely run recovery concurrently.

## Runtime bounds

- A `JoinSet` is capped at configured concurrency; no unbounded tasks are spawned.
- Claiming stops while at capacity, providing database and runtime backpressure.
- Handler timeouts are enforced by Tokio, while retry schedules remain durable PostgreSQL timestamps.
- Leases renew at half their configured duration.
- Shutdown stops new claims, waits for active tasks up to the grace period, and leaves unfinished leases for recovery if the grace expires.

## Retry policy

Retryable errors use exponential backoff capped by `WORKER_RETRY_MAX_SECS`, with bounded positive jitter. Permanent payload/unknown-handler errors enter dead letter immediately. `test.fail_once` and `test.sleep` exist only outside production to verify retry, lease, cancellation, and crash behavior.

## Handler registry

- `report.generate`: validates numeric input and produces JSON aggregates or CSV content.
- `data.transform`: applies allowlisted field selection or rename operations to JSON records.
- `test.fail_once`: development/test-only retry verification.
- `test.sleep`: bounded development/test-only failure-injection handler.

Arbitrary commands, scripts, filesystem access, and user-supplied code are not supported.

