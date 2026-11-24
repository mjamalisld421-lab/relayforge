# Roadmap

RelayForge is planned as eight incremental phases. A phase is complete only when its acceptance criteria are implemented and verified; planned items must not be presented as current capabilities.

## 1. Rust Foundations & Setup

**Status:** application implementation and Rust quality checks are complete. Docker runtime checks remain pending on machines where Docker is unavailable; Phase 1 is not marked fully complete until those infrastructure checks pass.

- Cargo workspace with API, worker, and shared crates
- Validated environment configuration
- Axum liveness endpoint and independent Tokio worker heartbeat
- Structured logging and graceful shutdown
- PostgreSQL/Redis Compose services
- Tests, smoke test, CI, and contributor documentation


## 2. Core Backend & Database

- Design the job state machine and PostgreSQL schema
- Add versioned migrations and SQLx compile-time checked queries
- Introduce connection pooling and a truthful readiness endpoint
- Implement enqueue, fetch, and list APIs with validation
- Establish durable idempotency semantics

## 3. Distributed Job Engine

- Transactional job claiming safe across multiple workers
- Leases, heartbeats, timeouts, and abandoned-job recovery
- Scheduled jobs, concurrency controls, and bounded polling
- Attempt records and deterministic state transitions

## 4. Reliability & Webhooks

- Retry policies with exponential backoff and jitter
- Dead-letter queues and replay controls
- Durable webhook deliveries, signing, timeout handling, and audit trail
- Failure classification and operator recovery workflows

## 5. Security & Multi-Tenancy

- Tenant isolation model
- API keys, scoped authorization, rotation, and secure hashing
- Rate limits, secret management, and security audit events
- Threat model and abuse controls

## 6. Monitoring Dashboard

- Next.js operator dashboard
- Job, attempt, queue, and webhook views
- Filtering, pagination, retry/cancel actions, and tenant context
- Accessible loading, error, and empty states

## 7. Testing & Performance

- Integration and end-to-end suites with isolated infrastructure
- Property tests for state transitions and failure injection
- Load tests, profiling, capacity targets, and regression baselines
- Observability validation and recovery drills

## 8. Deployment & Portfolio

- Production containers and hardened runtime configuration
- Deployment manifests, migrations, backups, and runbooks
- Metrics, traces, alerts, SLOs, and incident examples
- Architecture diagrams, demo environment, and portfolio case study

