# Authentication and authorization

RelayForge uses invite-only local authentication so it does not depend on a paid or externally configured identity provider. Passwords use Argon2id with random salts. Session and API-key secrets come from the operating system CSPRNG and PostgreSQL stores only SHA-256 token hashes; a database leak alone is insufficient to recover high-entropy credentials.

## Bootstrap and login

On an empty database only, set `BOOTSTRAP_ADMIN_EMAIL` and a random `BOOTSTRAP_ADMIN_PASSWORD` of at least 12 characters, start the API once, then remove both variables. Startup refuses partial bootstrap configuration and never logs either value. Login creates a 12-hour opaque session. Production cookies are `Secure`, and all cookies are HttpOnly, Path `/`, and SameSite=Strict. Logout and server-side revocation take effect immediately.

Browser mutations require the random CSRF token returned by login in `X-CSRF-Token`. The server compares its SHA-256 hash with the session record. The current workspace is selected with `X-Workspace-Id` and must be an active membership; arbitrary identity headers are never trusted.

## Permission matrix

| Capability | Owner | Admin | Developer | Viewer |
|---|---:|---:|---:|---:|
| Read jobs/webhooks | yes | yes | yes | yes |
| Create/cancel/retry jobs | yes | yes | yes | no |
| Configure/publish/replay webhooks | yes | yes | yes | no |
| Create/revoke API keys | yes | yes | no | no |
| Invite/remove non-owner members | yes | yes | no | no |
| Grant, demote, or remove owners | yes | no | no | no |
| Create another workspace | yes | yes | yes | yes |

The database prevents removing or demoting the final owner. Backend handlers enforce the matrix; dashboard visibility is convenience only.

## API keys

Keys have an `rfk_...` visible prefix and a separate random secret. Only the creation response contains the full value. Supported scopes are `jobs:read`, `jobs:write`, `webhooks:read`, `webhooks:write`, and `events:publish`. Keys are bound to one workspace, can expire, record last use, and stop authenticating as soon as revoked.

## Tenant and abuse controls

Every job, event, endpoint, delivery, and derived attempt is reached through a workspace predicate. Legacy records migrate into a locked workspace with no member rather than being assigned to an arbitrary user. PostgreSQL serializes workspace quota checks and atomically increments per-identity rate windows, so adding API instances does not bypass limits. Audit logs record identity and metadata but omit credentials and payloads.
