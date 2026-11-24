mod config;
mod routes;

use anyhow::{Context, Result};
use tokio::{net::TcpListener, signal};
use tracing_subscriber::EnvFilter;

use crate::config::ApiConfig;

#[tokio::main]
async fn main() -> Result<()> {
    let config = ApiConfig::from_env().context("failed to load API configuration")?;
    init_tracing()?;

    let listener = TcpListener::bind(config.api_addr)
        .await
        .with_context(|| format!("failed to bind API listener to {}", config.api_addr))?;

    tracing::info!(
        service = "relayforge-api",
        environment = %config.app_env,
        address = %config.api_addr,
        "API started"
    );

    axum::serve(listener, routes::router())
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("API server failed")?;

    tracing::info!(service = "relayforge-api", "API stopped");
    Ok(())
}

fn init_tracing() -> Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init()
        .map_err(|error| anyhow::anyhow!("failed to initialize tracing subscriber: {error}"))
}

async fn shutdown_signal() {
    match signal::ctrl_c().await {
        Ok(()) => tracing::info!(service = "relayforge-api", "shutdown signal received"),
        Err(error) => tracing::error!(%error, "failed to listen for shutdown signal"),
    }
}
