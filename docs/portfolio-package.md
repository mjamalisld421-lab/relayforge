# RelayForge portfolio package

## Resume entry

**RelayForge — Distributed Job Processing & Webhook Platform | Rust, Axum, Tokio, PostgreSQL, Next.js**
Engineered a multi-tenant background job platform with transactional `SKIP LOCKED` claiming, renewable leases, fencing tokens, durable retries/dead letters, idempotent submission, and signed webhook delivery. Built invite-only authentication, RBAC, scoped API keys, quotas, audit trails, SSRF defenses, a responsive operations console, and 35 Rust/PostgreSQL tests plus browser and process-level fault drills. Verified crash recovery and measured a 100-job local workload across one, two, and four workers.

## LinkedIn project description

RelayForge is my production-oriented Rust infrastructure project for work that must outlive an HTTP request. PostgreSQL is the durable source of truth; independent Tokio workers coordinate with atomic claims, leases, and fencing instead of depending on in-process memory. The platform includes bounded retries, dead-letter replay, encrypted HMAC webhook secrets, tenant-scoped APIs, RBAC, API keys, and a Next.js control plane.

The most valuable work was reliability engineering: concurrent idempotency tests, stale-write rejection, real worker termination and lease recovery, a guarded PostgreSQL outage drill, receiver failure injection, browser automation, dependency auditing, and measured—not invented—benchmark results. The source is designed to be reproducible without Docker. A full public backend is intentionally not claimed because current no-card free tiers do not provide durable always-on worker compute.

## Technical case study

### Problem and solution

Long-running work tied to request processes disappears on crashes and becomes difficult to observe. RelayForge separates an authenticated API from independently scalable workers while keeping every job, attempt, retry deadline, lease, event, and webhook delivery in PostgreSQL.

### Architecture and database design

The API validates and transactionally records work. Workers use `FOR UPDATE SKIP LOCKED` to claim different rows without a central broker. Partial indexes keep claim scans focused on eligible states. Unique workspace/idempotency constraints settle duplicate races in the database. Webhook publication creates its event, matching delivery rows, and worker jobs in one transaction.

### Concurrency and crash recovery

A claim increments a fencing token and records a renewable lease. Completion predicates include the worker identity and token. After expiry, another worker marks the old attempt `LEASE_EXPIRED`, requeues the job, and receives a newer token. The old worker's late completion updates zero rows and is rejected. This gives safe ownership transfer while correctly retaining at-least-once semantics.

### Security

Argon2id passwords, hashed opaque sessions, CSRF, strict cookies, RBAC, hashed scoped API keys, quotas, audit records, AES-GCM webhook secret encryption, exact-byte HMAC signing, redirect denial, public-address validation, DNS pinning, and bounded outbound I/O are applied server-side.

### Trade-offs and measurements

PostgreSQL simplifies durable transactions and operational ownership at portfolio scale, but polling and fixed-window rate-limit writes constrain high-scale throughput. The 100-job baseline completed at 7.88 jobs/s with one worker; four workers reduced end-to-end P95 from 11.21 seconds to 953 ms, while the aggregate four-worker run was visibly distorted by the intentional request limiter. The project documents that limitation and does not claim linear scaling.

## Interview preparation

- **Why Rust?** Memory safety, explicit concurrency, predictable resource use, and compiler-enforced contracts suit long-running infrastructure processes.
- **How does claiming work?** A short transaction selects eligible rows `FOR UPDATE SKIP LOCKED`, marks ownership/lease/fence, and creates an attempt. Competing workers skip locked rows.
- **Why is Redis optional?** It can provide wakeups/caches, but durable correctness stays in PostgreSQL so losing Redis cannot erase jobs.
- **Why no Docker requirement?** Native PostgreSQL and binaries reduce local prerequisites; Compose remains optional, and the architecture does not depend on container semantics.
- **How do workers coordinate?** Database row locks arbitrate claims; leases transfer abandoned work; fencing rejects stale writers.
- **Why not exactly once?** External effects and durable acknowledgement cannot generally be one atomic transaction. RelayForge is at-least-once and requires idempotent handlers/effects.
- **How do retries survive restarts?** Failure state, attempt history, attempt count, and the next scheduled timestamp are committed in PostgreSQL.
- **How are webhooks signed?** HMAC-SHA256 covers `timestamp.raw_body`; IDs and timestamps are sent in headers and the raw bytes are transmitted unchanged.
- **How is SSRF prevented?** Production requires HTTPS/443, resolves and rejects non-public IPs, pins the accepted addresses, disables redirects, and bounds time/response size.
- **How is tenancy enforced?** Auth resolves a workspace identity/role/scope, and every repository query/mutation includes `workspace_id`; cross-tenant tests exercise this boundary.
- **What happens on a crash?** The lease expires, a live worker records the abandoned attempt, reclaims with a newer fence, and stale completion is rejected.
- **What did performance show?** More workers reduced queue latency in the tested workload, but API throttling distorted later submission totals; no linear-scaling claim is made.

## 60–90 second demonstration script

1. **0–10s:** Show the landing page and explain that RelayForge moves durable work out of request paths.
2. **10–25s:** Open the overview; point to live PostgreSQL-derived job states, retries, webhook outcomes, and active worker capacity.
3. **25–40s:** Create a `report.generate` job, open its detail drawer, and show the persisted attempt/result.
4. **40–55s:** Show a dead-letter job and manual retry, then explain leases and fencing with the architecture diagram.
5. **55–70s:** Open webhook delivery history and describe exact-body HMAC, encrypted secrets, retries, and SSRF controls.
6. **70–85s:** Show the test/benchmark report: worker crash recovered as `LEASE_EXPIRED` then `SUCCEEDED`; 35 Rust tests and six browser scenarios pass.
7. **85–90s:** Close on the verified public dashboard/API/worker deployment and its honest boundary: Railway trial/free credit does not imply a permanent availability SLA.

## Assets

Genuine screenshots are stored under `docs/assets/screenshots/`. They are captured from the running application by `apps/dashboard/scripts/capture-screenshots.mjs`; authenticated dashboard images use real local API/database state and secrets are never written to image metadata or source files.
