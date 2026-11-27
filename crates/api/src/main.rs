mod auth;
mod config;
mod error;
mod routes;
mod state;

use anyhow::{Context, Result};
use tokio::{net::TcpListener, signal};
use tracing_subscriber::EnvFilter;

use crate::{config::ApiConfig, state::AppState};

#[tokio::main]
async fn main() -> Result<()> {
    let config = ApiConfig::from_env().context("failed to load API configuration")?;
    init_tracing()?;
    let pool = relayforge_storage::connect(&config.database_url, config.database_max_connections)
        .await
        .context("failed to connect to PostgreSQL")?;
    relayforge_storage::migrate(&pool)
        .await
        .context("failed to run database migrations")?;
    let security = relayforge_storage::SecurityRepository::new(pool.clone());
    bootstrap_owner(&security).await?;
    let state = AppState {
        jobs: relayforge_storage::JobRepository::new(pool.clone()),
        webhooks: relayforge_storage::WebhookRepository::new(pool.clone()),
        webhook_cipher: relayforge_webhook::SecretCipher::from_hex(&config.webhook_master_key)
            .context("failed to configure webhook secret encryption")?,
        allow_private_webhooks: config.allow_private_webhooks,
        security,
        secure_cookies: config.app_env == "production",
        operations: relayforge_storage::OperationsRepository::new(pool.clone()),
        registration_enabled: config.registration_enabled,
    };

    let listener = TcpListener::bind(config.api_addr)
        .await
        .with_context(|| format!("failed to bind API listener to {}", config.api_addr))?;

    tracing::info!(
        service = "relayforge-api",
        environment = %config.app_env,
        address = %config.api_addr,
        "API started"
    );

    axum::serve(listener, routes::router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("API server failed")?;

    tracing::info!(service = "relayforge-api", "API stopped");
    Ok(())
}

async fn bootstrap_owner(repository: &relayforge_storage::SecurityRepository) -> Result<()> {
    let email = std::env::var("BOOTSTRAP_ADMIN_EMAIL").ok();
    let password = std::env::var("BOOTSTRAP_ADMIN_PASSWORD").ok();
    match (email, password) {
        (None, None) => Ok(()),
        (Some(email), Some(password)) => {
            let hash = auth::hash_password(&password)
                .context("invalid bootstrap administrator password")?;
            if repository
                .bootstrap_owner(
                    &email,
                    "RelayForge Owner",
                    &hash,
                    "Default Workspace",
                    "default-workspace",
                )
                .await?
            {
                tracing::info!("initial owner and workspace created");
            }
            Ok(())
        }
        _ => {
            anyhow::bail!("BOOTSTRAP_ADMIN_EMAIL and BOOTSTRAP_ADMIN_PASSWORD must be set together")
        }
    }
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
