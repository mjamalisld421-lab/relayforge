# Architecture

## Design goals

RelayForge is being built as infrastructure rather than as an in-process task helper. Its central constraints are durable state, explicit service boundaries, independent scaling, predictable failure handling, and observable behavior. Phase 1 establishes those boundaries without pretending that the queue engine exists.

## Why Rust

Rust provides memory safety without garbage collection, explicit ownership, strong type-driven error handling, and predictable runtime characteristics. Those properties suit long-running workers that manage concurrency and must remain reliable under load. The workspace uses idiomatic `Result` propagation rather than exceptions or panics in runtime paths. Rust's compile-time checks also make service contracts and concurrency decisions visible during development.

For developers coming from TypeScript, ownership means values have a clear lifetime and owner; shared mutable state must be explicit. Phase 1 avoids unnecessary shared state entirely. `anyhow` supplies contextual errors at binary boundaries, while domain types remain ordinary structs.

## Why Axum and Tokio

Tokio is the asynchronous runtime for network IO, timers, and shutdown signals. Axum builds on Tokio and the Tower ecosystem with typed extractors and a small routing model. The API uses `TcpListener` plus `axum::serve`, and router construction is separate from socket binding so tests can call the application as a service without opening a port.

## Why separate API and worker processes

The API accepts and reports work; workers execute work. Keeping them as different binaries prevents HTTP load from sharing a failure domain with job execution, allows independent scaling and deployments, and avoids coupling worker availability to the API process. The Phase 1 heartbeat proves the worker has its own event loop and shutdown lifecycle; it is not a readiness claim.

## Why a Cargo workspace

A virtual workspace gives all crates one dependency lockfile, consistent edition and metadata, and unified quality commands. It preserves clear package boundaries while keeping early development simple. Code enters `relayforge-shared` only when both processes genuinely need it; this avoids a catch-all utility crate.

## Storage responsibilities

PostgreSQL is the source of truth for job definitions, state transitions, attempts, schedules, webhook events, and delivery records. Event publication stores the event, matching deliveries, and worker jobs in one transaction, so an accepted event cannot silently lose its required work.

Redis will support ephemeral coordination such as rate limiting, short-lived signals, caches, and possibly wake-up notifications. It must never be the only persistent record of a job. Losing Redis should degrade coordination, not erase durable work.

## Service boundaries

```mermaid
flowchart LR
    Browser[Next.js dashboard] -->|same-origin proxy| API[Axum API]
    Client[API client] -->|session or scoped key| API
    API -->|transactions| PG[(PostgreSQL)]
    Worker[Tokio workers] -->|SKIP LOCKED / leases / fencing| PG
    Worker -->|signed HTTPS| Receiver[Webhook receivers]
    Redis[(Redis: optional wakeups/cache)] -. no durable truth .- API
    Redis -. optional .- Worker
```

```text
Browser -> Next.js dashboard -> relayforge-api -> PostgreSQL
                                           ^            ^
                                           |            |
                                      API clients   relayforge-worker

Redis: future ephemeral coordination shared by API/worker
```

- API owns HTTP transport, request validation, and future enqueue/query operations.
- Worker owns polling/claiming, execution orchestration, and future retry scheduling.
- Shared owns stable cross-process data contracts, not runtime wiring.
- Dashboard owns operator presentation and proxies same-origin requests; authorization remains in the API.
- PostgreSQL owns durable truth.
- Redis accelerates coordination but does not define durable truth.

## Current limitations

The current system has durable jobs, a real distributed worker engine, signed webhook delivery, tenant isolation, authentication, RBAC, rate limits, quotas, audit logs, operational summary queries, and a deployed management dashboard. The dashboard polls at a modest interval and is intentionally not a real-time event stream. Prometheus export exists for durable operational metrics; distributed tracing and historical analytics aggregation remain future work. The liveness endpoint only confirms that the API process can serve HTTP; readiness separately checks PostgreSQL.

## Future job-processing design

The next phases will define an explicit job state machine and migration-backed schema before adding API operations. Workers will claim work with PostgreSQL concurrency controls, record attempts transactionally, renew leases where needed, and make abandoned work reclaimable. Retry policies will use bounded backoff and deterministic state transitions. Idempotency keys will protect submission, and webhook attempts will be durable records with signing and dead-letter behavior. Redis may reduce polling latency or coordinate rate limits, but PostgreSQL remains authoritative.

That design is now implemented. Future evolution focuses on wakeup optimization, row-level security as defense in depth, richer telemetry, and production hosting rather than changing the durable ownership model.

