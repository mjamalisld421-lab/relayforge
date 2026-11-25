# Local benchmark report

The benchmark is a reproducible PowerShell workload over the real authenticated HTTP API, real worker processes, and native PostgreSQL. Run it only on local infrastructure:

```powershell
.\scripts\benchmark.ps1 -Jobs 100
```

The script writes ignored JSON evidence under `outputs/`. It uses unique idempotency keys, waits for every submitted job to reach a terminal state, and calculates submission latency in the client plus end-to-end latency from PostgreSQL's durable job timestamps.

## Test environment

- Windows 10 Pro host
- Intel64 Family 6 Model 142 CPU, 4 logical processors
- Rust 1.99.1 stable
- PostgreSQL 17.11 on `127.0.0.1:55432`
- Debug Rust binaries, native filesystem, one API process
- Synthetic `report.generate` jobs, five numeric inputs, worker concurrency 4
- Run date: 2026-11-25

## Observed 100-job results

| Workers | Submission jobs/s | Completion jobs/s | Submit P50 / P95 / P99 | End-to-end P50 / P95 / P99 | Result |
|---:|---:|---:|---:|---:|---|
| 1 | 102.32 | 7.88 | 8.23 / 21.94 / 37.21 ms | 6047.20 / 11210.20 / 11651.59 ms | 100 succeeded |
| 2 | 15.79 | 9.22 | 8.34 / 10.30 / 5378.15 ms | 1629.86 / 4254.25 / 4325.56 ms | 100 succeeded |
| 4 | 2.61 | 2.54 | 9.86 / 45.33 / 36862.97 ms | 558.21 / 953.00 / 1034.67 ms | 100 succeeded |

The two- and four-worker run totals are distorted by the intentional 120-request-per-minute database rate limiter: one submission waited 5.4 seconds and 36.9 seconds respectively for the minute window. The end-to-end percentiles still show reduced queue wait with more workers. These samples do **not** demonstrate linear scaling, and the debug build plus polling interval are not production capacity targets.

The 1,000 and 10,000 job workloads were not run in this pass. At the public API's deliberate per-identity limit, they would primarily benchmark throttling (roughly 9 and 84 minutes minimum) rather than the worker engine; bypassing the security control solely to create a larger headline number would be misleading. A future benchmark mode should use an isolated, explicitly configured load-test identity and release binaries before publishing higher-volume capacity claims.

CPU, memory, database connection utilization, retry overhead, recovery duration, and webhook latency are not fully profiled by this first harness. The worker crash drill establishes functional recovery, not a statistically meaningful recovery benchmark.
