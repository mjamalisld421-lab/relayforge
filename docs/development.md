# Development guide

## Environment setup

Install Git, Rustup, Visual Studio C++ Build Tools, PostgreSQL 17, and PowerShell 7. Docker is not required. On Windows, Rust's default MSVC target requires both the MSVC linker and a Windows SDK; Rustup alone is not sufficient.

Verify the environment:

```powershell
rustc --version
cargo --version
rustup --version
rustup component list --installed
& "C:\Program Files\PostgreSQL\17\bin\psql.exe" --version
git --version
```

The installed Rust components should include `rustfmt` and `clippy`. Add them if needed:

```powershell
rustup component add rustfmt clippy
```

Clone the repository, then initialize the isolated database and local configuration:

```powershell
.\scripts\setup-postgres.ps1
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

# Native PostgreSQL
.\scripts\start-postgres.ps1
.\scripts\stop-postgres.ps1
```

`compose.yaml` is optional legacy configuration. Do not run it on the same host port as the native project cluster.

## Testing requirements

Every change should be formatted and pass Clippy with warnings denied. New behavior needs a focused test at the lowest useful level. Router tests exercise the in-memory `Router`; PostgreSQL integration tests use only `TEST_DATABASE_URL`. Never point that variable at a shared or production database.

## Debugging

Increase log detail without changing code:

```powershell
$env:RUST_LOG = "relayforge_api=debug,relayforge_worker=debug,info"
```

If API startup fails, validate `API_ADDR` and check whether the port is already owned:

```powershell
Get-NetTCPConnection -LocalPort 3000 -ErrorAction SilentlyContinue
```

Use a different local address such as `API_ADDR=127.0.0.1:3001` rather than stopping an unrelated process. The project database defaults to port 55432 specifically to avoid common PostgreSQL installations on 5432/5433. Change the script port and both connection URLs together if it is occupied.

For dependency or type errors, start with `cargo check --workspace`. For a backtrace from an unexpected failure:

```powershell
$env:RUST_BACKTRACE = "1"
cargo test --workspace
```

## Windows troubleshooting

- `rustc` not found: restart the terminal after Rustup installation and confirm `%USERPROFILE%\.cargo\bin` is on `PATH`.
- `link.exe` missing or linker errors: install the Visual Studio 2022 **Desktop development with C++** workload and Windows SDK, then open a new terminal.
- PostgreSQL command missing: install the official PostgreSQL 17 Windows package or pass the scripts' `-PostgresBin` option.
- Script execution blocked: invoke the smoke test with `pwsh -ExecutionPolicy Bypass -File .\scripts\smoke-test.ps1`; do not weaken the machine-wide policy.
- Port conflict: inspect ownership with `Get-NetTCPConnection`; prefer alternate project ports rather than terminating unknown processes.

## Git conventions

- Create small commits with imperative messages, for example `add worker configuration validation`.
- Never commit `.env`, credentials, generated `target/` files, editor state, or local logs.
- Keep formatting-only changes separate from behavior changes when practical.
- Require CI to pass before merging and explain architectural tradeoffs in pull requests.
- Update docs and tests in the same change as behavior.

