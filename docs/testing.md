# Testing and failure injection

RelayForge tests invariants at the narrowest useful layer and reserves process-level tests for failure behavior that a unit test cannot prove.

## Automated suites

```powershell
cargo test --workspace --locked
Set-Location .\apps\dashboard
npm run build
npm run test:e2e
```

The Rust suite includes validation, retry bounds, handlers, cryptography, URL policy, RBAC, configuration, route behavior, and real PostgreSQL tests. The database tests serialize destructive fixture setup with an advisory lock and cover migrations, constraints, idempotency races, tenant isolation, atomic webhook publication, concurrent claims, lease expiry, fencing, retry persistence, replay, cancellation, and rate-limit concurrency.

Playwright runs Chromium at desktop and Pixel 7 profiles against the production build. API calls are deterministically intercepted for UI behavior; this keeps browser tests independent of credentials while the Rust/PostgreSQL suites verify the real API and persistence boundary. Six device-appropriate cases execute and two are explicitly skipped because their behavior belongs only to the other viewport.

## Controlled failure drills

Build and start the API before running these from the repository root:

```powershell
.\scripts\database-fault-test.ps1
.\scripts\worker-crash-test.ps1
```

`database-fault-test.ps1` resolves and validates the database directory before stopping anything. It refuses any cluster outside the repository's ignored `work` directory, restores PostgreSQL in a `finally` block, expects readiness to return 503, and verifies recovery.

`worker-crash-test.ps1` starts its own worker A, submits a development-only sleep job, terminates only that known PID after the lease is acquired, starts worker B, and requires durable attempt history of `LEASE_EXPIRED` followed by `SUCCEEDED`.

The webhook unit receiver covers 200, 429 with `Retry-After`, 500, delayed timeout, and connection refusal. PostgreSQL integration tests prove delivery retry/dead-letter persistence and stale worker completion rejection.

## Last local verification

On 2026-11-25 the database interruption emitted `DATABASE_FAULT_TEST_PASS`; readiness changed from 200 to 503 and back to 200, and both API and worker remained alive. The worker crash drill emitted `WORKER_CRASH_TEST_PASS` with two durable attempts: `LEASE_EXPIRED`, then `SUCCEEDED`.

These are local results, not claims about remotely executed GitHub Actions.
