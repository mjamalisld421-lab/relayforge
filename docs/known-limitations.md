# Known limitations

- The public API and worker are deployed on a Railway trial/free allowance that is time- and credit-limited. An always-polling worker consumes that allowance, so permanent 24/7 availability is not claimed.
- PostgreSQL tenant predicates are enforced in repositories and tests; row-level security is not yet a second database boundary.
- Public email/password registration is operational, but email verification, self-service password reset, MFA, and Google OAuth remain disabled until verified email and OAuth application credentials are configured. Unverified public accounts have outbound webhooks disabled.
- Rate limiting uses fixed PostgreSQL minute windows. It is consistent across replicas but adds write load and can create boundary bursts.
- Dashboard lists are capped and polling-based. There is no cursor UI, event stream, or historical analytics warehouse.
- Prometheus output is workspace-scoped and derived on demand. There are no process metrics, histograms, traces, alert rules, or hosted retention.
- Queue polling creates avoidable latency and database traffic. Redis/`LISTEN NOTIFY` wakeups remain optional future optimizations.
- Execution is at-least-once. A worker can perform an external side effect before losing its lease or database acknowledgement. Handlers and downstream systems must be idempotent; exactly-once execution is not claimed.
- Webhook consumers are responsible for constant-time signature verification and timestamp freshness. Endpoint mTLS and custom CAs are not implemented.
- Migrations are forward-only; destructive rollback uses a tested backup restore.
- Benchmarks cover 100-job local debug workloads. The 1,000/10,000 workloads, release profiling, CPU/RSS, pool saturation, and statistically repeated recovery timing remain future work.
- `chrono` is currently flagged unmaintained by RustSec with no fixed upgrade; replacement is tracked as maintenance debt.
- Redis is configured only as optional future infrastructure and is not used by current runtime paths.
