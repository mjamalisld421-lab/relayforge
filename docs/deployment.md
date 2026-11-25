# Deployment and operations

RelayForge needs three independently managed processes: an HTTP API, a continuously polling worker, and PostgreSQL. The Next.js dashboard is a fourth deployable that proxies browser requests to the API. A serverless request function is not a replacement for the worker.

## Free-tier assessment (verified 2026-11-26)

| Provider | Finding | RelayForge disposition |
|---|---|---|
| Vercel Hobby | Free for personal projects, but functions have finite invocation durations. | Suitable for the dashboard only. Not a worker host. |
| Render Free | Free web services sleep after 15 minutes without inbound traffic; free PostgreSQL expires after 30 days; background workers require paid compute. | Not suitable for durable free API + worker + database operation. |
| Railway Free | No card required, three services up to 0.5 GB each and a sleeping Postgres are available, but only $1 monthly shared usage. A polling worker remains awake due outbound database traffic and consumes the allowance. Services stop when credit is exhausted. | Useful for a short demonstration, not honest 24/7 processing. Configuration examples are included under `deploy/`, but no deployment is claimed. |

Official references: [Vercel Hobby](https://vercel.com/docs/plans/hobby), [Vercel function limits](https://vercel.com/docs/functions/limitations), [Render free limitations](https://render.com/docs/free), and [Railway Free](https://docs.railway.com/pricing/free-plan).

No paid infrastructure was activated. Because no durable always-on free combination was verified, the full backend remains locally reproducible rather than misleadingly labeled deployed.

## Native release

On a host with the MSVC runtime (Windows) or a compatible Linux runtime:

```powershell
.\scripts\build-release.ps1
```

The script builds locked release binaries, copies the API and worker to ignored `outputs/release`, and prints SHA-256 hashes. Build on the same target family as the destination; Rust binaries are not cross-platform artifacts.

## Production configuration

Start from `config/production.env.example` in the provider's secret manager. Never commit the rendered file.

- Generate `WEBHOOK_MASTER_KEY` from 32 cryptographically random bytes encoded as 64 hex characters.
- Use PostgreSQL TLS (`sslmode=require` or stricter provider CA verification).
- Set `APP_ENV=production`; this enables Secure session cookies, removes development-only handlers, and rejects private webhook destinations.
- Keep `ALLOW_PRIVATE_WEBHOOKS=false`.
- Bind `API_ADDR` to the platform listener, normally `0.0.0.0:<port>`.
- Set dashboard `RELAYFORGE_API_URL` server-side. Browsers use the same-origin Next.js proxy, so the API does not need permissive cross-origin CORS.
- Do not set bootstrap credentials after the first owner exists.

## Migration and startup order

1. Provision PostgreSQL and restrict network access to the API/worker services.
2. Back up the database.
3. Run one API or worker release against the database; SQLx migrations execute before serving/claiming.
4. Confirm `/health/ready` returns 200.
5. Start worker replicas.
6. Deploy the dashboard with its proxy target.

For stricter change control, run a reviewed migration job using the same release before scaling application processes. Current migrations are forward-only; rollback means restoring the pre-migration backup and redeploying the previous binaries.

## Process commands

```text
relayforge-api
relayforge-worker
```

Both handle Ctrl+C/SIGINT gracefully. The worker stops claiming, waits for active work up to its grace period, and relies on lease recovery if termination exceeds that period. Configure the process manager to send a graceful signal before a hard kill and restart on nonzero exit.

## Backup and recovery

Use provider-managed backups where available and test restores. Native PostgreSQL example:

```powershell
pg_dump --format=custom --no-owner --file relayforge.backup $env:DATABASE_URL
createdb relayforge_restore_test
pg_restore --no-owner --dbname $env:RESTORE_DATABASE_URL relayforge.backup
```

Never print connection URLs in CI logs. Recovery acceptance requires migrations present, row counts checked, a sample job/attempt/webhook chain readable, and the API readiness check passing before traffic returns.

## Rollback

1. Stop new deployments and workers.
2. Preserve logs and take an incident snapshot/backup.
3. If schema-compatible, redeploy the previous API and worker binaries.
4. If a migration is incompatible, restore the verified pre-migration backup to a new database and switch secrets atomically.
5. Verify readiness, authentication, tenant isolation, job processing, and webhook delivery before reopening traffic.

Sleeping free services delay scheduled work and retry deadlines until both database and worker wake. RelayForge never claims 24/7 processing on such a deployment.
