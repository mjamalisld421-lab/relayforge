# Operational observability

RelayForge emits structured `tracing` events with request correlation, worker IDs, job IDs, attempt numbers, fencing tokens, webhook delivery IDs, and state transitions where applicable. Secret values, session tokens, API keys, passwords, and webhook signing secrets are never logged.

## Health model

- `GET /health/live` proves only that the API event loop can serve HTTP.
- `GET /health/ready` checks PostgreSQL and returns 503 with a generic body when durable storage is unavailable.

Keeping these separate prevents an orchestrator from treating a database outage as a process crash while still removing an unready API from traffic.

## Prometheus endpoint

`GET /api/v1/metrics` returns Prometheus text format for the authenticated workspace. It requires the same authentication and `jobs:read` authorization as the dashboard and intentionally omits workspace IDs from labels to reduce information disclosure and label cardinality.

Current gauges/counters cover queue depth by durable state, running/succeeded/cancelled/dead-letter work, persisted retries, webhook delivery outcomes, and average completed execution duration. Values are derived from PostgreSQL, so they survive process restarts and describe durable truth rather than one process's memory.

Example:

```text
relayforge_jobs{state="queued"} 12
relayforge_retry_attempts_total 4
relayforge_webhook_deliveries{state="dead_letter"} 1
relayforge_job_execution_milliseconds 18.2
```

This Phase 7 endpoint is pull-based and workspace-scoped. It does not yet provide histograms, process CPU/RSS, PostgreSQL pool saturation, OpenTelemetry traces, or centralized log retention.
