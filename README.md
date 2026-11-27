# RelayForge

RelayForge is a production-oriented background job processing and webhook delivery platform written in Rust. It is designed to grow into durable, observable infrastructure for submitting asynchronous work, executing it independently, retrying failures, and delivering webhooks safely.

RelayForge now includes a secure multi-tenant PostgreSQL API, distributed worker engine, reliable signed-webhook subsystem, and responsive Next.js operations console with live tenant-scoped data.

![RelayForge dashboard overview](docs/assets/screenshots/dashboard-overview.png)

## Why RelayForge?

Applications often need work to continue outside an HTTP request: email delivery, report generation, third-party synchronization, and webhooks. RelayForge aims to provide a clear operational model for that work while keeping durable job state in PostgreSQL and using Redis only for ephemeral coordination.

## Architecture

```mermaid
flowchart LR
    Browser[Next.js dashboard] --> API[Axum API]
    API --> PG[(PostgreSQL 17)]
    Worker1[Tokio worker A] --> PG
    Worker2[Tokio worker B] --> PG
    Worker1 --> Hooks[Signed webhook receivers]
    Worker2 --> Hooks
    Redis[(Redis optional)] -. wakeups/cache only .- API
```

The Cargo workspace contains five focused crates:

- `relayforge-api`: Axum HTTP entry point and routing.
- `relayforge-worker`: independent Tokio process for bounded durable execution.
- `relayforge-shared`: types genuinely shared across processes.
- `relayforge-storage`: SQLx repositories and versioned PostgreSQL migrations.
- `relayforge-webhook`: encryption, HMAC signing, SSRF validation, and HTTP delivery.

PostgreSQL 17 is the source of truth for durable jobs. Redis remains optional for future ephemeral optimization and is not required by the application. See [docs/architecture.md](docs/architecture.md) and [docs/database.md](docs/database.md).

Reliability evidence and operational guidance live in [testing](docs/testing.md), [benchmarks](docs/benchmarks.md), [observability](docs/observability.md), and the [security review](docs/security-review.md).

## Technology stack

- Rust 2024 edition with the stable toolchain
- Tokio asynchronous runtime
- Axum HTTP framework
- Serde JSON models
- `tracing` structured application logs
- Native PostgreSQL 17; Docker Compose is an optional legacy alternative
- GitHub Actions CI
- Next.js 16, React, TypeScript, Tailwind CSS, and Recharts

## Requirements

- Git
- Rust installed through Rustup, including rustfmt and Clippy
- On Windows: Visual Studio 2022 Build Tools with **Desktop development with C++** (MSVC toolchain and Windows SDK)
- Native PostgreSQL 17
- Docker Desktop is not required
- PowerShell 7 recommended for the smoke test

Windows installation options:

```powershell
winget install --id Rustlang.Rustup -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e `
  --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id PostgreSQL.PostgreSQL.17 -e
```

Restart the terminal after installation, then verify with the commands in [docs/development.md](docs/development.md).

## Setup (Windows PowerShell)

From the repository root:

```powershell
rustup show
cargo build --workspace
.\scripts\setup-postgres.ps1
```

The setup script creates an isolated cluster under ignored `work/`, binds it only to `127.0.0.1:55432`, creates separate development and test databases, generates a random password, enables SCRAM authentication, and writes credentials only to ignored `.env`. It does not alter unrelated PostgreSQL services.

On later sessions, use `.\scripts\start-postgres.ps1` and `.\scripts\stop-postgres.ps1`.

## Run the services

Use separate terminals from the repository root.

API:

```powershell
cargo run -p relayforge-api
```

Worker (run multiple independent instances in separate terminals as needed):

```powershell
cargo run -p relayforge-worker
```

Dashboard (third terminal):

```powershell
Set-Location .\apps\dashboard
npm install
npm run dev
```

Open `http://127.0.0.1:3001`. `RELAYFORGE_API_URL` may override the dashboard proxy target; it defaults to `http://127.0.0.1:3000`. The `/demo` route is explicitly labeled and browser-only: it never submits work or displays fabricated production telemetry.

Stop either process with Ctrl+C. The API defaults to `127.0.0.1:3000`; each worker has a unique identity, bounded concurrency, renewable leases, and a durable heartbeat record.

## Health endpoint

```powershell
Invoke-RestMethod http://127.0.0.1:3000/health/live
```

Response:

```json
{
  "service": "relayforge-api",
  "status": "ok"
}
```

This is process liveness only. `GET /health/ready` separately verifies PostgreSQL connectivity.

Create a durable job:

```powershell
$headers = @{ "Idempotency-Key" = "example-report-001" }
$body = @{
  job_type = "report.generate"
  queue_name = "reports"
  payload = @{ values = @(4, 8, 15, 16, 23, 42) }
  max_attempts = 3
} | ConvertTo-Json -Depth 5

Invoke-RestMethod -Method Post -Uri http://127.0.0.1:3000/api/v1/jobs `
  -Headers $headers -ContentType application/json -Body $body
```

With the API running, execute the end-to-end route smoke test:

```powershell
pwsh -File .\scripts\smoke-test.ps1
```

Use `-BaseUrl http://127.0.0.1:4000` if `API_ADDR` uses a different port.

## Quality commands

```powershell
cargo fmt --all
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace
cargo test --workspace
cargo build --workspace
Set-Location .\apps\dashboard
npm run typecheck
npm run lint
npm run build
npm run test:e2e
```

## PostgreSQL check

```powershell
& "C:\Program Files\PostgreSQL\17\bin\psql.exe" $env:DATABASE_URL `
  -c "SELECT current_database(), current_user, version();"
```

`compose.yaml` remains an optional alternative. Docker is not required by the application, tests, CI, or primary development workflow.

## Environment variables

| Variable | Default/example | Purpose |
|---|---|---|
| `APP_ENV` | `development` | Environment label included in non-sensitive startup logs |
| `API_ADDR` | `127.0.0.1:3000` | API listen socket; must be a valid IP socket address |
| `RUST_LOG` | `info` | `tracing` filter directive |
| `POSTGRES_PASSWORD` | generated locally | Native or optional Compose PostgreSQL password |
| `POSTGRES_PORT` | `55432` | Isolated native PostgreSQL host port |
| `DATABASE_URL` | `postgres://relayforge_app:...@127.0.0.1:55432/relayforge_dev` | Development database connection |
| `TEST_DATABASE_URL` | `postgres://relayforge_app:...@127.0.0.1:55432/relayforge_test` | Dedicated integration-test database |
| `DATABASE_MAX_CONNECTIONS` | `10` | Maximum API PostgreSQL pool size |
| `REDIS_URL` | `redis://127.0.0.1:6379` | Optional future optimization; not required |
| `WORKER_HEARTBEAT_SECS` | `5` | Positive integer heartbeat interval in seconds |
| `WORKER_QUEUES` | `default,reports,data,webhooks` | Comma-separated queues this worker may claim |
| `WORKER_CONCURRENCY` | `4` | Maximum active handler tasks |
| `WORKER_POLL_INTERVAL_MS` | `500` | Durable claim polling interval |
| `WORKER_LEASE_SECS` | `30` | Renewable ownership lease duration |
| `WORKER_EXECUTION_TIMEOUT_SECS` | `60` | Per-attempt handler timeout |
| `WORKER_SHUTDOWN_GRACE_SECS` | `30` | Grace period for active tasks during shutdown |
| `WORKER_RETRY_BASE_SECS` | `2` | Exponential retry base delay |
| `WORKER_RETRY_MAX_SECS` | `300` | Maximum retry delay including jitter |
| `WEBHOOK_MASTER_KEY` | 64 hex characters | AES-256-GCM key for recoverable signing-secret encryption; generate per environment |
| `ALLOW_PRIVATE_WEBHOOKS` | `false` | Development-only loopback/private receiver escape hatch; rejected in production |
| `WEBHOOK_TIMEOUT_SECS` | `10` | Total outbound delivery timeout |
| `BOOTSTRAP_ADMIN_EMAIL` | unset | One-time first-owner email; must be paired with a password and removed after bootstrap |
| `BOOTSTRAP_ADMIN_PASSWORD` | unset | One-time Argon2id bootstrap password; minimum 12 characters and never committed |
| `RELAYFORGE_API_URL` | `http://127.0.0.1:3000` | Server-side dashboard proxy target; never exposed as a browser credential |

Secrets and connection strings are never logged by the application.

## Current capabilities (Phase 7)

- Modular Cargo workspace and locked dependency graph
- Axum liveness route with correct JSON and standard 404 behavior
- Independently scalable Tokio workers with bounded concurrency
- Validated configuration and local `.env` loading
- Structured logs and graceful Ctrl+C shutdown
- Native PostgreSQL setup/start/stop scripts and optional Compose definition
- Versioned SQL migrations with durable jobs and attempt history
- Job submission, listing, retrieval, filtering, and attempt-history APIs
- Database-enforced idempotency with concurrent duplicate protection
- Separate PostgreSQL readiness and process-only liveness endpoints
- Atomic `SKIP LOCKED` claims, renewable leases, and fencing tokens
- Durable retry schedules, dead-letter transitions, and manual replay
- Crash recovery, stale-completion rejection, cooperative cancellation, and attempt history
- Allowlisted aggregate-report and JSON-transform handlers
- Webhook endpoint lifecycle, subscriptions, encrypted secrets, and one-time secret disclosure
- Atomic event, delivery, and durable job publication with event-id conflict protection
- Exact-byte HMAC-SHA256 delivery signatures, stable identifiers, and idempotency headers
- SSRF controls with production HTTPS/443 enforcement, IP filtering, DNS pinning, no redirects, and bounded I/O
- Retry-aware delivery history, dead-letter state, and manual replay
- Invite-only Argon2id login, opaque revocable sessions, strict cookies, expiration, and CSRF validation
- Tenant-scoped jobs, events, endpoints, deliveries, attempts, idempotency keys, and mutations
- Owner/admin/developer/viewer RBAC with guarded role changes and last-owner protection
- Hashed scoped API keys with prefixes, expiration, last-used tracking, one-time display, and revocation
- Database-authoritative concurrent rate limits, workspace quotas, and security audit logs
- Live tenant-scoped overview metrics and worker-capacity API
- Responsive authenticated dashboard for jobs, attempts, workers, webhooks, credentials, and members
- Job create/search/filter/detail/cancel/retry workflows plus endpoint, event, and signing-secret operations
- Same-origin dashboard API proxy, accessible loading/error/empty states, and clearly isolated safe demo
- Dashboard type-check, lint, and production-build gates in CI
- Authenticated Prometheus metrics for durable job, retry, dead-letter, execution, and webhook state
- Genuine Chromium desktop/mobile tests plus guarded database-outage and worker-crash drills
- Reproducible local benchmark harness and documented 100-job one/two/four-worker baseline
- RustSec and npm dependency audits with explicit transitive-risk disposition
- Unit, route, and real PostgreSQL integration tests
- Formatting, linting, test, build, smoke-test, and CI workflows

## Planned capabilities

Higher-volume release benchmarks, richer telemetry/tracing, PostgreSQL row-level security, Redis-assisted wakeups, and durable production hosting remain future work. See [docs/roadmap.md](docs/roadmap.md).

## Reliability and performance evidence

- 35 Rust tests pass, including four PostgreSQL integration tests covering concurrency, fencing, tenancy, atomic publication, constraints, and rate limits.
- Six genuine Chromium desktop/mobile scenarios pass; two device-specific cases are explicitly skipped on the non-applicable viewport.
- A real worker process kill recovered one job with durable attempts `LEASE_EXPIRED` → `SUCCEEDED`.
- A guarded database outage changed readiness 200 → 503 → 200 while API and worker processes survived.
- The one-worker 100-job baseline submitted at 102.32 jobs/s and completed at 7.88 jobs/s; end-to-end P50/P95/P99 were 6.05/11.21/11.65 seconds. See [benchmarks](docs/benchmarks.md) for the two/four-worker comparison and rate-limit caveats.

## Deployment status

RelayForge is publicly deployed and production-verified:

- Dashboard: <https://relayforge-dashboard.vercel.app>
- Registration: <https://relayforge-dashboard.vercel.app/register>
- Safe fictional demo: <https://relayforge-dashboard.vercel.app/demo>
- API liveness: <https://relayforge-production-981d81e3.up.railway.app/health/live>
- API readiness: <https://relayforge-production-981d81e3.up.railway.app/health/ready>
- Source: <https://github.com/mjamalisld421-lab/relayforge>

The API and independent worker run on Railway against a Neon PostgreSQL database; the dashboard runs on Vercel. The current Railway trial/free allowance is credit-limited, so this is a verified portfolio deployment rather than a claim of permanent 24/7 availability. See [deployment](docs/deployment.md) and [known limitations](docs/known-limitations.md).

Self-service registration creates an isolated owner workspace and secure session in one PostgreSQL transaction. New public accounts receive 25 jobs/day, five active jobs, three active API keys, five retries per job, a 64 KiB payload limit, and a 30-day scheduling horizon. Outbound webhooks remain disabled until operator approval because verified email delivery and a managed abuse-assessment provider are not configured.

```powershell
.\scripts\build-release.ps1
```

This produces native API/worker binaries and SHA-256 hashes under ignored `outputs/release`. No Docker image or paid registry is required.

## Documentation map

- [Architecture](docs/architecture.md), [job state machine](docs/job-state-machine.md), and [worker engine](docs/worker-engine.md)
- [API](docs/api.md), [database](docs/database.md), and [webhooks](docs/webhooks.md)
- [Authentication](docs/authentication.md), [security](docs/security.md), and [security review](docs/security-review.md)
- [Testing](docs/testing.md), [observability](docs/observability.md), and [benchmarks](docs/benchmarks.md)
- [Deployment](docs/deployment.md), [known limitations](docs/known-limitations.md), and [final release report](docs/final-release-report.md)
- [Portfolio package](docs/portfolio-package.md)

## License

RelayForge is available under the [MIT License](LICENSE).

