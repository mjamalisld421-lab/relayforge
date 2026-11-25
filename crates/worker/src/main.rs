mod config;
mod engine;
mod handlers;

use anyhow::{Context, Result};
use tokio::signal;
use tracing_subscriber::EnvFilter;

use crate::{
    config::WorkerConfig,
    engine::WorkerEngine,
    handlers::{HandlerRegistry, WebhookServices},
};

#[tokio::main]
async fn main() -> Result<()> {
    let config = WorkerConfig::from_env().context("failed to load worker configuration")?;
    init_tracing()?;
    let pool = relayforge_storage::connect(&config.database_url, config.database_max_connections)
        .await
        .context("failed to connect worker to PostgreSQL")?;
    relayforge_storage::migrate(&pool)
        .await
        .context("failed to run database migrations")?;

    tracing::info!(
        service = "relayforge-worker",
        environment = %config.app_env,
        worker_id = %config.worker_id,
        queues = ?config.queues,
        concurrency = config.concurrency,
        "worker started"
    );

    let webhook_cipher = relayforge_webhook::SecretCipher::from_hex(&config.webhook_master_key)
        .context("failed to initialize webhook secret encryption")?;
    let handlers = HandlerRegistry::new(
        &config.app_env,
        Some(WebhookServices {
            repository: relayforge_storage::WebhookRepository::new(pool.clone()),
            cipher: webhook_cipher,
            allow_private_destinations: config.allow_private_webhooks,
            timeout: config.webhook_timeout,
        }),
    );
    let engine = WorkerEngine::new(
        config,
        relayforge_storage::WorkerRepository::new(pool),
        handlers,
    );
    engine
        .run(async {
            signal::ctrl_c()
                .await
                .context("failed to listen for shutdown signal")
        })
        .await?;

    tracing::info!(service = "relayforge-worker", "worker stopped");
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
