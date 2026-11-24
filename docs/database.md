# Database

PostgreSQL is RelayForge's authoritative store. Redis and Docker are not required. The primary Windows workflow uses the official PostgreSQL 17 binaries and creates a project-owned cluster under ignored `work/postgres17-data` on `127.0.0.1:55432`.

## Local setup

```powershell
.\scripts\setup-postgres.ps1
.\scripts\start-postgres.ps1
.\scripts\stop-postgres.ps1
```

Setup creates:

- Login role `relayforge_app` with a cryptographically random local password.
- Development database `relayforge_dev`.
- Integration-test database `relayforge_test`.
- SCRAM-SHA-256 host authentication.
- Local `.env` connection URLs; the password is never printed or committed.

The scripts do not register a Windows service or modify existing PostgreSQL installations. Override `-PostgresBin`, `-DataDirectory`, or `-Port` when required.

## Migrations

Migrations live in `crates/storage/migrations` and run during API startup. SQLx records applied versions in `_sqlx_migrations`. A migration failure prevents server startup; schema drift is not silently ignored.

The initial schema contains:

- `jobs`: durable state, schedule, priority, lease ownership, fencing token, idempotency fingerprint, result, and errors.
- `job_attempts`: execution identity, worker and fencing ownership, timing, results, and errors.
- PostgreSQL enums for job and attempt states.
- Partial uniqueness for idempotency keys.
- Claim-oriented partial indexes for queued and retry-scheduled work.
- Check constraints for attempt bounds, lease pairs, and completed-attempt timestamps.

PostgreSQL timestamps are used for durable scheduling and future leases. Phase 3 adds atomic claiming and recovery operations to the existing repository.

## Safety

Integration tests require `TEST_DATABASE_URL` and truncate only `relayforge_test`. Never point that variable at development, production, or another shared database. CI creates an isolated test role and database directly on the runner without containers.

