# HTTP API

All Phase 2 job routes are under `/api/v1`. JSON errors have a stable `{ "error": { "code", "message" } }` envelope. Every response includes `x-request-id`; a UUID is generated when the request does not provide one.

## Health

- `GET /health/live`: process liveness only; independent of PostgreSQL.
- `GET /health/ready`: executes a lightweight PostgreSQL query and returns 200 only when the database is reachable.

## Jobs

### Create

`POST /api/v1/jobs`

```json
{
  "job_type": "report.generate",
  "queue_name": "reports",
  "payload": { "values": [4, 8, 15, 16, 23, 42] },
  "priority": 10,
  "max_attempts": 3
}
```

Optional `scheduled_at` is an RFC 3339 timestamp. `priority` ranges from -100 to 100 and `max_attempts` from 1 to 100. Identifiers accept letters, numbers, dots, underscores, and hyphens. Payloads are limited to 256 KiB within a 1 MiB request-body limit.

Send `Idempotency-Key` for safe retry. The first request returns 201. An equivalent retry returns 200 with the original job. Reusing the key for different normalized request fields returns 409. A partial unique PostgreSQL index and transaction-safe `INSERT ... ON CONFLICT` protect concurrent requests.

### List

`GET /api/v1/jobs?status=QUEUED&queue_name=reports&limit=25&offset=0`

Results are ordered by `created_at DESC, id DESC`. Limit ranges from 1 to 100.

### Details and attempts

- `GET /api/v1/jobs/{id}`
- `GET /api/v1/jobs/{id}/attempts`
- `POST /api/v1/jobs/{id}/cancel`
- `POST /api/v1/jobs/{id}/retry`

The attempts endpoint returns an empty array for a known job with no executions and 404 for an unknown job.
Cancellation immediately transitions queued jobs and is cooperative for running handlers; it cannot reverse external side effects. Retry adds one attempt of capacity to a dead-letter job while retaining its existing attempt history.

## Webhooks

- `POST/GET /api/v1/webhook-endpoints`
- `GET/PUT/DELETE /api/v1/webhook-endpoints/{id}`
- `POST /api/v1/webhook-endpoints/{id}/rotate-secret`
- `POST /api/v1/events`
- `GET /api/v1/webhook-deliveries?limit=25`
- `GET /api/v1/webhook-deliveries/{id}`
- `GET /api/v1/webhook-deliveries/{id}/attempts`
- `POST /api/v1/webhook-deliveries/{id}/replay`

Endpoint creation and rotation return the new signing secret exactly once. Ordinary reads never return encrypted material or plaintext secrets. Publishing an event atomically stores the event, matching delivery records, and durable worker jobs. Reusing an `event_id` with the exact payload returns the original publication; different bytes return 409.

Production endpoint URLs must use HTTPS on port 443 and resolve exclusively to public addresses. `ALLOW_PRIVATE_WEBHOOKS=true` exists only for controlled development receivers and is rejected when `APP_ENV=production`.

