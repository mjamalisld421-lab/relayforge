# Security model

Phase 5 reviewed the primary application boundaries: authentication, CSRF, authorization, tenant isolation, credential storage, outbound SSRF, request size, rate limiting, and auditability.

- SQL values use SQLx bind parameters. Dynamic job filtering is assembled with `QueryBuilder` bindings.
- Operational routes reject unauthenticated calls. Repository reads and mutations include the authenticated workspace, returning safe denials for cross-tenant identifiers.
- Passwords use Argon2id. High-entropy session/API-key values are hash-only. Webhook signing secrets require reversible use and therefore use AES-256-GCM under an external master key.
- Browser sessions use HttpOnly/SameSite cookies, expiration, server revocation, and a per-session CSRF token. Production adds `Secure`.
- API keys are scoped, tenant-bound, expirable, revocable, one-time disclosed, and excluded from logs.
- PostgreSQL-backed rate windows and workspace row locks make limits authoritative across concurrent API instances.
- Webhook SSRF controls require production HTTPS/443, reject private/link-local/metadata destinations, pin validated DNS addresses, disable redirects, and bound time and response bytes.

Accepted current limitations: transactional email, password reset, MFA, and external OAuth are not configured; public accounts remain restricted until email verification becomes available; the fixed-window limiter can be bursty at minute boundaries; and application-level predicates are used instead of PostgreSQL row-level security. These are documented rather than represented as solved.
