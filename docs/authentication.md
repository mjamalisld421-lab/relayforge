# Authentication and authorization

RelayForge supports self-service email/password registration and operator-created members without depending on a paid identity provider. Passwords use Argon2id with random salts. Session and API-key secrets come from the operating system CSPRNG and PostgreSQL stores only SHA-256 token hashes; a database leak alone is insufficient to recover high-entropy credentials.

`POST /api/v1/auth/register` normalizes email addresses, validates names and a 12-character mixed-class password, requires terms acknowledgement, and transactionally creates the user, isolated workspace, owner membership, audit event, and 12-hour session. A case-insensitive unique index provides concurrent duplicate protection. New public workspaces start with restricted quotas and outbound webhooks disabled until an operator approves them.

Registration has two kill switches: `REGISTRATION_ENABLED=false` stops requests at the API, while `application_settings.registration_enabled` stops them authoritatively in PostgreSQL. The same settings row caps total accounts and registrations per hour under a row lock. A hidden honeypot rejects simple automated submissions. This intentionally conservative control is appropriate for the current portfolio deployment; a production consumer service should add a managed bot-assessment provider.

## Bootstrap and login

On an empty database only, set `BOOTSTRAP_ADMIN_EMAIL` and a random `BOOTSTRAP_ADMIN_PASSWORD` of at least 12 characters, start the API once, then remove both variables. Startup refuses partial bootstrap configuration and never logs either value. Login and registration create a 12-hour opaque session. Production cookies are `Secure`, and all cookies are HttpOnly, Path `/`, and SameSite=Strict. Logout and server-side revocation take effect immediately. Account APIs support profile updates, password change with reauthentication and global session revocation, session inventory/revocation, and retained-audit account disabling.

## External identity and email status

Google OAuth is not exposed because this deployment has no dedicated Google OAuth client ID/secret, verified redirect configuration, or consent-screen configuration. An authorized Google user session is not a substitute for application OAuth credentials, and RelayForge does not render a nonfunctional button.

Email verification and password recovery are not exposed because no verified transactional-email provider/domain is configured and no paid service was authorized. Public accounts are therefore explicitly marked unverified, receive conservative job quotas, and cannot create outbound webhook destinations. Adding these flows requires a verified sender plus expiring, single-use token delivery; the schema reserves `email_verified_at` for that upgrade.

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
