# Job state machine

```text
QUEUED ───────────────┐
  │ eligible          │ cancel
  ▼                   ▼
RUNNING ──────────> CANCELLED
  │ success
  ├───────────────> SUCCEEDED
  │ retryable failure / expired lease with attempts remaining
  ▼
RETRY_SCHEDULED ───> RUNNING
  │ attempts exhausted or permanent failure
  ▼
DEAD_LETTER ── manual retry ──> QUEUED
```

PostgreSQL constraints protect attempt counts, lease pairs, and terminal attempt timestamps. Transitions are executed conditionally against the current state. A manual dead-letter retry increments `max_attempts` by one instead of resetting `attempt_count`, preserving unique attempt numbering and history.

RelayForge provides at-least-once execution. If a worker performs an external side effect and fails before persisting success, another worker may execute the job again. Exactly-once execution is not claimed; handlers and downstream APIs should use idempotency keys where possible.

Cancellation of queued or retry-scheduled work is immediate. Running cancellation is cooperative and observed during lease renewal. It prevents RelayForge from accepting a later handler result but cannot undo side effects that already occurred.

