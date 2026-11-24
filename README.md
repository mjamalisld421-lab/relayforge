# RelayForge

RelayForge is a production-oriented background job processing and webhook delivery platform written in Rust. It is designed to grow into durable, observable infrastructure for submitting asynchronous work, executing it independently, retrying failures, and delivering webhooks safely.

Phase 1 establishes the engineering foundation: independently runnable API and worker processes, shared models, validated configuration, local PostgreSQL and Redis infrastructure, automated checks, and CI. It intentionally does **not** claim to process jobs yet.

## Why RelayForge?

Applications often need work to continue outside an HTTP request: email delivery, report generation, third-party synchronization, and webhooks. RelayForge aims to provide a clear operational model for that work while keeping durable job state in PostgreSQL and using Redis only for ephemeral coordination.

## Architecture

The Cargo workspace contains three focused crates:

- `relayforge-api`: Axum HTTP entry point and routing.
- `relayforge-worker`: independent Tokio process; Phase 1 emits a configurable heartbeat.
- `relayforge-shared`: types genuinely shared across processes.

PostgreSQL 17 is reserved as the future source of truth for durable jobs. Redis 7 is reserved for ephemeral coordination, rate limiting, and caching. Neither service is required by the Phase 1 binaries or CI. See [docs/architecture.md](docs/architecture.md) for the design rationale.

## Technology stack

- Rust 2024 edition with the stable toolchain
- Tokio asynchronous runtime
- Axum HTTP framework
- Serde JSON models
- `tracing` structured application logs
- PostgreSQL 17 and Redis 7 through Docker Compose
- GitHub Actions CI

## Requirements

- Git
- Rust installed through Rustup, including rustfmt and Clippy
- On Windows: Visual Studio 2022 Build Tools with **Desktop development with C++** (MSVC toolchain and Windows SDK)
- Docker Desktop with Compose v2 for local infrastructure
- PowerShell 7 recommended for the smoke test

Windows installation options:

```powershell
winget install --id Rustlang.Rustup -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e `
  --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Docker.DockerDesktop -e
```

Restart the terminal after installation, then verify with the commands in [docs/development.md](docs/development.md).

## Setup (Windows PowerShell)

From the repository root:

```powershell
Copy-Item .env.example .env   # only when .env does not already exist
rustup show
cargo build --workspace
docker compose config
docker compose up -d
docker compose ps
```

The checked-in example uses development-only credentials. Choose a different `POSTGRES_PASSWORD` and update `DATABASE_URL` to match if the environment is exposed beyond local development. Local `.env` files are ignored by Git.

## Run the services

Use separate terminals from the repository root.

API:

```powershell
cargo run -p relayforge-api
```

Worker:

```powershell
cargo run -p relayforge-worker
```

Stop either process with Ctrl+C. The API defaults to `127.0.0.1:3000`; the worker logs a heartbeat every five seconds.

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

This is a process liveness check, not a database readiness or job-processing guarantee.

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
```

## Infrastructure checks

```powershell
docker compose exec postgres psql -U relayforge -d relayforge -c "SELECT current_database(), current_user;"
docker compose exec redis redis-cli ping
```

Use `docker compose down` to stop containers. Do not add `--volumes` unless intentionally deleting local PostgreSQL data.

## Environment variables

| Variable | Default/example | Purpose |
|---|---|---|
| `APP_ENV` | `development` | Environment label included in non-sensitive startup logs |
| `API_ADDR` | `127.0.0.1:3000` | API listen socket; must be a valid IP socket address |
| `RUST_LOG` | `info` | `tracing` filter directive |
| `POSTGRES_PASSWORD` | `dev_only_change_me` | Local Compose PostgreSQL password |
| `DATABASE_URL` | `postgres://relayforge:...@127.0.0.1:5432/relayforge` | Reserved for Phase 2 database access |
| `REDIS_URL` | `redis://127.0.0.1:6379` | Reserved for future Redis access |
| `WORKER_HEARTBEAT_SECS` | `5` | Positive integer heartbeat interval in seconds |

Secrets and connection strings are never logged by the application.

## Current capabilities (Phase 1)

- Modular Cargo workspace and locked dependency graph
- Axum liveness route with correct JSON and standard 404 behavior
- Independently runnable Tokio worker heartbeat
- Validated configuration and local `.env` loading
- Structured logs and graceful Ctrl+C shutdown
- Unit, configuration, and route tests
- Local PostgreSQL/Redis Compose definition with health checks
- Formatting, linting, test, build, smoke-test, and CI workflows

## Planned capabilities

Durable job schemas, database migrations, enqueue APIs, claiming semantics, retries, dead-letter queues, idempotency, webhook delivery, authentication, multi-tenancy, metrics, tracing, a dashboard, load testing, and production deployment are planned—not implemented. See [docs/roadmap.md](docs/roadmap.md).

## License

RelayForge is available under the [MIT License](LICENSE).

