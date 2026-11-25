# Reliable webhooks

RelayForge persists an event, one delivery per matching active subscription, and one `webhook.deliver` job per delivery in a single PostgreSQL transaction. The worker performs network I/O only after committing and releasing database locks. Delivery is at least once: a receiver can observe a duplicate if the remote side accepts a request immediately before the worker loses its lease or connection.

## Signing and receiver verification

Creation and rotation return a random `whsec_...` signing secret once. RelayForge stores only AES-256-GCM ciphertext and a random nonce; `WEBHOOK_MASTER_KEY` stays outside PostgreSQL and source control. Rotation increments a visible secret version.

The signature input is the ASCII timestamp, a period, then the exact transmitted JSON bytes:

```text
HMAC-SHA256(secret, timestamp + "." + raw_request_body)
X-RelayForge-Signature: v1=<lowercase hex digest>
```

Receivers must read the raw body before JSON parsing, reject timestamps outside a small tolerance (commonly five minutes), and compare the digest in constant time. Rust receivers can call `relayforge_webhook::verify_signature` after checking freshness:

```rust
let age = current_unix_time.abs_diff(timestamp);
let accepted = age <= 300
    && relayforge_webhook::verify_signature(secret, timestamp, raw_body, signature_header);
```

Every request also includes `X-RelayForge-Event-Id`, `X-RelayForge-Delivery-Id`, `X-RelayForge-Timestamp`, and `Idempotency-Key`. Receivers should deduplicate on the delivery ID.

## Retry behavior

2xx responses succeed. Timeouts, connection errors, HTTP 408, 425, 429, and 5xx are retryable. Numeric `Retry-After` values on 429 responses are capped and combined with RelayForge's bounded exponential backoff. Other HTTP responses are terminal. Attempt status, bounded response text, and error details are durable; exhausted deliveries enter `DEAD_LETTER` and can be replayed as a new delivery.

## Destination security

Production permits HTTPS on port 443 only, rejects URL credentials and non-public IPv4/IPv6 ranges, resolves DNS before sending, pins Reqwest to the validated addresses, disables redirects, limits connection and total request time, and reads at most 64 KiB of response content. `ALLOW_PRIVATE_WEBHOOKS=true` permits HTTP/private targets for local tests only and is invalid in production configuration.

## Local controlled receiver

Set `ALLOW_PRIVATE_WEBHOOKS=true` only in ignored `.env`, run the API and a worker that claims the `webhooks` queue, then start:

```powershell
.\scripts\webhook-receiver.ps1 -OutputPath .\work\received-webhook.json
```

The script accepts one request on `127.0.0.1:38080`, records non-secret verification evidence, returns 200, and exits.
