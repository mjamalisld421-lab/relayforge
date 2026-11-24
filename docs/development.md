# Development guide

## Environment setup

Install Git, Rustup, Visual Studio C++ Build Tools, Docker Desktop, and PowerShell 7. On Windows, Rust's default MSVC target requires both the MSVC linker and a Windows SDK; Rustup alone is not sufficient.

Verify the environment:

```powershell
rustc --version
cargo --version
rustup --version
rustup component list --installed
docker --version
docker compose version
git --version
```

The installed Rust components should include `rustfmt` and `clippy`. Add them if needed:

```powershell
rustup component add rustfmt clippy
```

Clone the repository, then create local configuration only when it is absent:

```powershell
if (-not (Test-Path .env)) { Copy-Item .env.example .env }
```

Never commit `.env`. If changing the local PostgreSQL password, keep `POSTGRES_PASSWORD` and the password segment of `DATABASE_URL` consistent.

## Common commands

```powershell
# Run services in separate terminals
cargo run -p relayforge-api
cargo run -p relayforge-worker

# Quality gate
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace
cargo test --workspace
cargo build --workspace

# Infrastructure
docker compose config
docker compose up -d
docker compose ps
docker compose logs postgres redis
docker compose down
```

Do not use `docker compose down --volumes` during normal development because it deletes the PostgreSQL named volume.

## Testing requirements

Every change should be formatted and pass Clippy with warnings denied. New behavior needs a focused test at the lowest useful level. Router tests should exercise the in-memory `Router`; use the PowerShell smoke test for a running process. Phase 1 tests intentionally require neither PostgreSQL nor Redis, keeping CI deterministic.

## Debugging

Increase log detail without changing code:

```powershell
$env:RUST_LOG = "relayforge_api=debug,relayforge_worker=debug,info"
```

If API startup fails, validate `API_ADDR` and check whether the port is already owned:

```powershell
Get-NetTCPConnection -LocalPort 3000 -ErrorAction SilentlyContinue
```

Use a different local address such as `API_ADDR=127.0.0.1:3001` rather than stopping an unrelated process. If Compose reports occupied ports, inspect ports 5432 and 6379 before changing `compose.yaml`; do not disrupt an existing database. A project-specific override file can safely map alternative host ports later, but matching URLs must also be updated.

For dependency or type errors, start with `cargo check --workspace`. For a backtrace from an unexpected failure:

```powershell
$env:RUST_BACKTRACE = "1"
cargo test --workspace
```

## Windows troubleshooting

- `rustc` not found: restart the terminal after Rustup installation and confirm `%USERPROFILE%\.cargo\bin` is on `PATH`.
- `link.exe` missing or linker errors: install the Visual Studio 2022 **Desktop development with C++** workload and Windows SDK, then open a new terminal.
- Docker command missing: start Docker Desktop and enable WSL 2 or Hyper-V as supported by the machine.
- Script execution blocked: invoke the smoke test with `pwsh -ExecutionPolicy Bypass -File .\scripts\smoke-test.ps1`; do not weaken the machine-wide policy.
- Port conflict: inspect ownership with `Get-NetTCPConnection`; prefer alternate project ports rather than terminating unknown processes.

## Git conventions

- Create small commits with imperative messages, for example `add worker configuration validation`.
- Never commit `.env`, credentials, generated `target/` files, editor state, or local logs.
- Keep formatting-only changes separate from behavior changes when practical.
- Require CI to pass before merging and explain architectural tradeoffs in pull requests.
- Update docs and tests in the same change as behavior.

