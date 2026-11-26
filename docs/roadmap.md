# Roadmap

RelayForge is planned as eight incremental phases. A phase is complete only when its acceptance criteria are implemented and verified; planned items must not be presented as current capabilities.

## 1. Rust Foundations & Setup

**Status:** complete under the revised non-Docker infrastructure policy.

- Cargo workspace with API, worker, and shared crates
- Validated environment configuration
- Axum liveness endpoint and independent Tokio worker heartbeat
- Structured logging and graceful shutdown
- PostgreSQL/Redis Compose services
- Tests, smoke test, CI, and contributor documentation


## 2. Core Backend & Database

**Status:** complete and verified against native PostgreSQL 17.11.

- Durable job and attempt schema with database invariants and indexes
- Versioned SQLx migrations and pooled PostgreSQL access
- Liveness/readiness separation and request correlation IDs
- Validated enqueue, fetch, list, filter, pagination, and attempt APIs
- Database-enforced idempotency with concurrent race verification

## 3. Distributed Job Engine

**Status:** complete and verified with two independent worker processes and PostgreSQL fault tests.

- Transactional `FOR UPDATE SKIP LOCKED` claiming across multiple workers
- Renewable leases, worker heartbeats, fencing tokens, timeouts, and crash recovery
- Scheduled jobs, bounded concurrency, backpressure, and durable retry scheduling
- Exponential backoff with bounded jitter and dead-letter transitions
- Allowlisted report, data-transform, and development verification handlers
- Queued/running cancellation plus dead-letter replay
- Durable attempt history and stale-completion rejection

## 4. Reliability & Webhooks

**Status:** complete and verified with a controlled HTTP receiver and native PostgreSQL.

- Encrypted endpoint signing secrets, subscription management, archival, and rotation
- Atomic event publication, delivery records, and durable `webhook.deliver` jobs
- Exact-byte HMAC signatures, timeouts, bounded responses, response classification, and `Retry-After`
- Production SSRF controls, durable attempt history, dead-letter state, and replay controls

## 5. Security & Multi-Tenancy

**Status:** complete and verified with live authentication plus PostgreSQL isolation/concurrency tests.

- Invite-only users, expiring/revocable sessions, strict cookies, CSRF, and server-side identity
- Tenant-scoped repositories and owner/admin/developer/viewer authorization
- Hashed scoped API keys with one-time disclosure, expiration, usage tracking, and revocation
- Database-authoritative rate limits, quotas, security audit events, and last-owner protections

## 6. Monitoring Dashboard

**Status:** complete and verified with production builds plus responsive browser checks.

- Next.js operator dashboard backed by authenticated, tenant-scoped APIs
- Live overview metrics, job/attempt, worker, webhook, API-key, and member views
- Search, status filtering, retry/cancel, job/event/endpoint creation, secret rotation, and tenant context
- Responsive landing, login, safe labeled demo, loading, error, empty, and mobile navigation states
- TypeScript, ESLint, and production-build checks in CI

## 7. Testing & Performance

**Status:** complete with local Rust/PostgreSQL/Playwright runs, controlled failure drills, dependency review, and an honest 100-job benchmark baseline.

- Integration and browser end-to-end suites with isolated infrastructure
- Controlled database interruption, process crash recovery, fencing, and webhook fault injection
- Reproducible local benchmark harness and documented limitations
- Authenticated Prometheus-compatible durable operational metrics
- RustSec and npm dependency review with accepted risks recorded

## 8. Deployment & Portfolio

**Status:** complete and externally verified. Public source/CI, Vercel dashboard, Railway API/worker, and Neon PostgreSQL are live; Railway trial/free availability is explicitly credit-limited.

- Native release build, hardened environment template, migration/backup/rollback runbook
- Verified free-tier assessment with honest sleeping-worker limitations
- Architecture diagrams, genuine screenshot workflow, case study, resume/LinkedIn copy, and demo script
- Public GitHub repository with passing CI and a production Vercel dashboard
- Railway API plus independent worker connected to Neon PostgreSQL
- Live job, webhook, authentication, tenant-isolation, rate-limit, and recovery acceptance checks

