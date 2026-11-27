# Security review

Review date: 2026-11-27. Scope: Rust API/worker/storage/webhook crates, Next.js dashboard, configuration, CI, locked dependencies, and the production deployment.

| Area | Evidence and disposition |
|---|---|
| SQL injection | Repositories use bound SQLx parameters; dynamic filter values are not interpolated. Benchmark SQL only interpolates locally generated UUID-format values and a server-returned UUID in an operator-only script. |
| SSRF and redirects | Production webhooks require HTTPS/443, reject private/reserved resolved addresses, pin DNS, disable redirects, limit response bytes, and apply connect/total timeouts. |
| Tenant access | Every durable user resource carries `workspace_id`; repositories and API routes scope reads and mutations. Cross-tenant integration tests pass. Application predicates are used rather than PostgreSQL RLS, an accepted defense-in-depth gap. |
| Authentication/session | Self-service and operator-created Argon2id credentials, transactional workspace/session creation, random hashed session tokens, expiration/revocation, HTTP-only SameSite=Strict cookies, and Secure cookies in production. No MFA or password reset yet. |
| API keys/secrets | API keys are random and hashed, shown once, scoped, expirable, revocable, and prefix-identifiable. Webhook secrets use AES-256-GCM at rest. Master keys remain deployment secrets. |
| CSRF/XSS/redirects | Session mutations require a hashed CSRF token. React escapes rendered data; JSON is rendered as text. The app has no user-controlled redirect target. A production Content-Security-Policy is still recommended. |
| Resource use/races | 1 MiB request limit, bounded worker concurrency, bounded retries/timeouts, quotas, rate limits, transaction guards, fencing, and idempotency constraints. Polling and retained-list queries need future scale tuning. |
| Replay/signatures | RBAC and scopes guard job and webhook replay. Webhooks sign timestamp plus exact raw body with HMAC-SHA256 and stable delivery/event IDs. Consumers must enforce timestamp freshness. |

Production verification confirmed Secure, HttpOnly, SameSite=Strict session cookies; invalid and revoked API keys returned 401; cross-tenant job reads and webhook replays returned 404; private webhook destinations returned 422; endpoint responses did not expose encrypted or plaintext secrets; an exact transmitted webhook body passed HMAC-SHA256 verification; and a controlled rate test returned 120 successes followed by 20 HTTP 429 responses. Bootstrap environment credentials were removed after the initial owner account was created.

Public-registration production verification additionally confirmed transactional isolated workspace creation, normalized duplicate rejection, real worker execution, cross-tenant and existing-owner data denial, restricted outbound webhooks and member invitations for unverified accounts, active API-key and job-capacity enforcement, session inventory, logout/login, and password-confirmed retained-audit account disabling.

## Dependency audit

`npm audit --omit=dev` reported zero vulnerabilities. `cargo audit` loaded 1,568 advisories and found three initial findings. `url` was upgraded from 2.5.8 to patched 2.5.9. Two remaining lockfile advisories (`libsqlite3-sys` and `rsa`) come from SQLx optional SQLite/MySQL drivers; `cargo tree --target all -i` confirmed neither is in RelayForge's compiled graph because SQLx defaults are disabled and only PostgreSQL is enabled. The verified command is:

```powershell
cargo audit --ignore RUSTSEC-2026-0459 --ignore RUSTSEC-2023-0071
```

It exits successfully with one warning: `chrono 0.4.45` is marked unmaintained by RUSTSEC-2026-0543 and has no fixed upgrade. Chrono is currently used by SQLx and domain timestamps; replacing it is tracked as an accepted maintenance risk, not silently suppressed.

No audit result is represented as a remotely executed CI result.
