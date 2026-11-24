mod config;

use std::future::Future;

use anyhow::{Context, Result};
use tokio::{signal, time::MissedTickBehavior};
use tracing_subscriber::EnvFilter;

use crate::config::WorkerConfig;

#[tokio::main]
async fn main() -> Result<()> {
    let config = WorkerConfig::from_env().context("failed to load worker configuration")?;
    init_tracing()?;

    tracing::info!(
        service = "relayforge-worker",
        environment = %config.app_env,
        heartbeat_seconds = config.heartbeat_interval.as_secs(),
        "worker started; job processing is not enabled in Phase 1"
    );

    run(config).await?;
    tracing::info!(service = "relayforge-worker", "worker stopped");
    Ok(())
}

async fn run(config: WorkerConfig) -> Result<()> {
    run_until_shutdown(config, async {
        signal::ctrl_c()
            .await
            .context("failed to listen for shutdown signal")
    })
    .await
}

async fn run_until_shutdown(
    config: WorkerConfig,
    shutdown: impl Future<Output = Result<()>>,
) -> Result<()> {
    let mut heartbeat = tokio::time::interval(config.heartbeat_interval);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    tokio::pin!(shutdown);

    loop {
        tokio::select! {
            _ = heartbeat.tick() => {
                tracing::info!(service = "relayforge-worker", "worker heartbeat");
            }
            result = &mut shutdown => {
                result?;
                tracing::info!(service = "relayforge-worker", "shutdown signal received");
                return Ok(());
            }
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{WorkerConfig, run_until_shutdown};

    #[tokio::test]
    async fn exits_cleanly_when_shutdown_completes() {
        let config = WorkerConfig {
            app_env: "test".to_owned(),
            heartbeat_interval: Duration::from_secs(1),
        };

        run_until_shutdown(config, async { Ok(()) })
            .await
            .expect("worker should stop cleanly");
    }
}
