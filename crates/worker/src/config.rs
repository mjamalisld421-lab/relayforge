use std::{env, process, time::Duration};

use anyhow::{Context, Result, ensure};
use uuid::Uuid;

const DEFAULT_APP_ENV: &str = "development";
const DEFAULT_HEARTBEAT_SECS: u64 = 5;
const DEFAULT_POLL_INTERVAL_MS: u64 = 500;
const DEFAULT_LEASE_SECS: u64 = 30;
const DEFAULT_EXECUTION_TIMEOUT_SECS: u64 = 60;
const DEFAULT_SHUTDOWN_GRACE_SECS: u64 = 30;
const DEFAULT_RETRY_BASE_SECS: u64 = 2;
const DEFAULT_RETRY_MAX_SECS: u64 = 300;
const DEFAULT_CONCURRENCY: usize = 4;
const DEFAULT_DATABASE_MAX_CONNECTIONS: u32 = 10;
const DEFAULT_WEBHOOK_TIMEOUT_SECS: u64 = 10;

#[derive(Clone)]
pub struct WorkerConfig {
    pub app_env: String,
    pub database_url: String,
    pub database_max_connections: u32,
    pub worker_id: String,
    pub queues: Vec<String>,
    pub concurrency: usize,
    pub poll_interval: Duration,
    pub heartbeat_interval: Duration,
    pub lease_duration: Duration,
    pub execution_timeout: Duration,
    pub shutdown_grace: Duration,
    pub retry_base: Duration,
    pub retry_max: Duration,
    pub webhook_master_key: String,
    pub allow_private_webhooks: bool,
    pub webhook_timeout: Duration,
}

#[derive(Default)]
pub struct WorkerConfigInput<'a> {
    pub app_env: Option<&'a str>,
    pub database_url: Option<&'a str>,
    pub database_max_connections: Option<&'a str>,
    pub worker_id: Option<&'a str>,
    pub queues: Option<&'a str>,
    pub concurrency: Option<&'a str>,
    pub poll_interval_ms: Option<&'a str>,
    pub heartbeat_secs: Option<&'a str>,
    pub lease_secs: Option<&'a str>,
    pub execution_timeout_secs: Option<&'a str>,
    pub shutdown_grace_secs: Option<&'a str>,
    pub retry_base_secs: Option<&'a str>,
    pub retry_max_secs: Option<&'a str>,
    pub webhook_master_key: Option<&'a str>,
    pub allow_private_webhooks: Option<&'a str>,
    pub webhook_timeout_secs: Option<&'a str>,
}

impl WorkerConfig {
    pub fn from_env() -> Result<Self> {
        dotenvy::dotenv().ok();
        let values = [
            env::var("APP_ENV").ok(),
            env::var("DATABASE_URL").ok(),
            env::var("DATABASE_MAX_CONNECTIONS").ok(),
            env::var("WORKER_ID").ok(),
            env::var("WORKER_QUEUES").ok(),
            env::var("WORKER_CONCURRENCY").ok(),
            env::var("WORKER_POLL_INTERVAL_MS").ok(),
            env::var("WORKER_HEARTBEAT_SECS").ok(),
            env::var("WORKER_LEASE_SECS").ok(),
            env::var("WORKER_EXECUTION_TIMEOUT_SECS").ok(),
            env::var("WORKER_SHUTDOWN_GRACE_SECS").ok(),
            env::var("WORKER_RETRY_BASE_SECS").ok(),
            env::var("WORKER_RETRY_MAX_SECS").ok(),
            env::var("WEBHOOK_MASTER_KEY").ok(),
            env::var("ALLOW_PRIVATE_WEBHOOKS").ok(),
            env::var("WEBHOOK_TIMEOUT_SECS").ok(),
        ];
        Self::from_values(WorkerConfigInput {
            app_env: values[0].as_deref(),
            database_url: values[1].as_deref(),
            database_max_connections: values[2].as_deref(),
            worker_id: values[3].as_deref(),
            queues: values[4].as_deref(),
            concurrency: values[5].as_deref(),
            poll_interval_ms: values[6].as_deref(),
            heartbeat_secs: values[7].as_deref(),
            lease_secs: values[8].as_deref(),
            execution_timeout_secs: values[9].as_deref(),
            shutdown_grace_secs: values[10].as_deref(),
            retry_base_secs: values[11].as_deref(),
            retry_max_secs: values[12].as_deref(),
            webhook_master_key: values[13].as_deref(),
            allow_private_webhooks: values[14].as_deref(),
            webhook_timeout_secs: values[15].as_deref(),
        })
    }

    pub fn from_values(input: WorkerConfigInput<'_>) -> Result<Self> {
        let app_env = input.app_env.unwrap_or(DEFAULT_APP_ENV).trim();
        ensure!(!app_env.is_empty(), "APP_ENV must not be empty");
        let database_url = input
            .database_url
            .context("DATABASE_URL is required")?
            .trim();
        ensure!(
            database_url.starts_with("postgres://") || database_url.starts_with("postgresql://"),
            "DATABASE_URL must be a PostgreSQL connection URL"
        );
        let database_max_connections = parse_positive(
            "DATABASE_MAX_CONNECTIONS",
            input.database_max_connections,
            DEFAULT_DATABASE_MAX_CONNECTIONS,
        )?;
        let worker_id = input
            .worker_id
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map_or_else(
                || {
                    let host = env::var("COMPUTERNAME").unwrap_or_else(|_| "relayforge".to_owned());
                    format!("{host}-{}-{}", process::id(), Uuid::new_v4())
                },
                str::to_owned,
            );
        ensure!(
            worker_id.len() <= 255,
            "WORKER_ID must not exceed 255 characters"
        );
        let queues = input
            .queues
            .unwrap_or("default,reports,data,webhooks")
            .split(',')
            .map(str::trim)
            .filter(|queue| !queue.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        ensure!(
            !queues.is_empty(),
            "WORKER_QUEUES must contain at least one queue"
        );
        ensure!(
            queues.iter().all(|queue| queue.len() <= 100),
            "worker queue names must not exceed 100 characters"
        );
        let concurrency =
            parse_positive("WORKER_CONCURRENCY", input.concurrency, DEFAULT_CONCURRENCY)?;
        ensure!(concurrency <= 256, "WORKER_CONCURRENCY must not exceed 256");
        let poll_interval_ms = parse_positive(
            "WORKER_POLL_INTERVAL_MS",
            input.poll_interval_ms,
            DEFAULT_POLL_INTERVAL_MS,
        )?;
        let heartbeat_secs = parse_positive(
            "WORKER_HEARTBEAT_SECS",
            input.heartbeat_secs,
            DEFAULT_HEARTBEAT_SECS,
        )?;
        let lease_secs = parse_positive("WORKER_LEASE_SECS", input.lease_secs, DEFAULT_LEASE_SECS)?;
        ensure!(lease_secs >= 3, "WORKER_LEASE_SECS must be at least 3");
        ensure!(
            heartbeat_secs < lease_secs,
            "WORKER_HEARTBEAT_SECS must be less than WORKER_LEASE_SECS"
        );
        let execution_timeout_secs = parse_positive(
            "WORKER_EXECUTION_TIMEOUT_SECS",
            input.execution_timeout_secs,
            DEFAULT_EXECUTION_TIMEOUT_SECS,
        )?;
        let shutdown_grace_secs = parse_positive(
            "WORKER_SHUTDOWN_GRACE_SECS",
            input.shutdown_grace_secs,
            DEFAULT_SHUTDOWN_GRACE_SECS,
        )?;
        let retry_base_secs = parse_positive(
            "WORKER_RETRY_BASE_SECS",
            input.retry_base_secs,
            DEFAULT_RETRY_BASE_SECS,
        )?;
        let retry_max_secs = parse_positive(
            "WORKER_RETRY_MAX_SECS",
            input.retry_max_secs,
            DEFAULT_RETRY_MAX_SECS,
        )?;
        ensure!(
            retry_base_secs <= retry_max_secs,
            "WORKER_RETRY_BASE_SECS must not exceed WORKER_RETRY_MAX_SECS"
        );
        let webhook_master_key = input
            .webhook_master_key
            .context("WEBHOOK_MASTER_KEY is required")?
            .trim();
        ensure!(
            webhook_master_key.len() == 64
                && webhook_master_key
                    .chars()
                    .all(|character| character.is_ascii_hexdigit()),
            "WEBHOOK_MASTER_KEY must be exactly 64 hexadecimal characters"
        );
        let allow_private_webhooks = parse_bool(
            "ALLOW_PRIVATE_WEBHOOKS",
            input.allow_private_webhooks,
            false,
        )?;
        ensure!(
            app_env != "production" || !allow_private_webhooks,
            "ALLOW_PRIVATE_WEBHOOKS must be false in production"
        );
        let webhook_timeout_secs = parse_positive(
            "WEBHOOK_TIMEOUT_SECS",
            input.webhook_timeout_secs,
            DEFAULT_WEBHOOK_TIMEOUT_SECS,
        )?;

        Ok(Self {
            app_env: app_env.to_owned(),
            database_url: database_url.to_owned(),
            database_max_connections,
            worker_id,
            queues,
            concurrency,
            poll_interval: Duration::from_millis(poll_interval_ms),
            heartbeat_interval: Duration::from_secs(heartbeat_secs),
            lease_duration: Duration::from_secs(lease_secs),
            execution_timeout: Duration::from_secs(execution_timeout_secs),
            shutdown_grace: Duration::from_secs(shutdown_grace_secs),
            retry_base: Duration::from_secs(retry_base_secs),
            retry_max: Duration::from_secs(retry_max_secs),
            webhook_master_key: webhook_master_key.to_owned(),
            allow_private_webhooks,
            webhook_timeout: Duration::from_secs(webhook_timeout_secs),
        })
    }
}

fn parse_bool(name: &str, value: Option<&str>, default: bool) -> Result<bool> {
    match value.map(str::trim) {
        None => Ok(default),
        Some("true" | "1") => Ok(true),
        Some("false" | "0") => Ok(false),
        Some(value) => anyhow::bail!("{name} must be true or false; got `{value}`"),
    }
}

fn parse_positive<T>(name: &str, value: Option<&str>, default: T) -> Result<T>
where
    T: std::str::FromStr + PartialOrd + Default + Copy,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let parsed = match value {
        Some(value) => value
            .trim()
            .parse::<T>()
            .with_context(|| format!("{name} must be a positive integer; got `{value}`"))?,
        None => default,
    };
    ensure!(parsed > T::default(), "{name} must be greater than zero");
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::{WorkerConfig, WorkerConfigInput};
    use std::time::Duration;

    fn database_input() -> WorkerConfigInput<'static> {
        WorkerConfigInput {
            database_url: Some("postgres://localhost/relayforge_test"),
            webhook_master_key: Some(
                "1111111111111111111111111111111111111111111111111111111111111111",
            ),
            ..Default::default()
        }
    }

    #[test]
    fn uses_default_worker_configuration() {
        let config = WorkerConfig::from_values(database_input()).expect("defaults should be valid");
        assert_eq!(config.app_env, "development");
        assert_eq!(config.heartbeat_interval, Duration::from_secs(5));
        assert_eq!(config.concurrency, 4);
        assert_eq!(config.queues, ["default", "reports", "data", "webhooks"]);
        assert_eq!(config.webhook_timeout, Duration::from_secs(10));
    }

    #[test]
    fn rejects_private_webhook_destinations_in_production() {
        let error = WorkerConfig::from_values(WorkerConfigInput {
            app_env: Some("production"),
            allow_private_webhooks: Some("true"),
            ..database_input()
        })
        .err()
        .expect("unsafe production setting should fail");
        assert!(error.to_string().contains("must be false in production"));
    }

    #[test]
    fn accepts_valid_environment_configuration() {
        let config = WorkerConfig::from_values(WorkerConfigInput {
            app_env: Some("test"),
            worker_id: Some("worker-test"),
            queues: Some("alpha,beta"),
            concurrency: Some("8"),
            heartbeat_secs: Some("4"),
            lease_secs: Some("20"),
            ..database_input()
        })
        .expect("valid values should parse");
        assert_eq!(config.worker_id, "worker-test");
        assert_eq!(config.queues, ["alpha", "beta"]);
        assert_eq!(config.concurrency, 8);
    }

    #[test]
    fn rejects_invalid_heartbeat_interval() {
        let error = WorkerConfig::from_values(WorkerConfigInput {
            heartbeat_secs: Some("often"),
            ..database_input()
        })
        .err()
        .expect("non-numeric interval should fail");
        assert!(error.to_string().contains("positive integer"));
    }

    #[test]
    fn rejects_zero_heartbeat_interval() {
        let error = WorkerConfig::from_values(WorkerConfigInput {
            heartbeat_secs: Some("0"),
            ..database_input()
        })
        .err()
        .expect("zero interval should fail");
        assert!(error.to_string().contains("greater than zero"));
    }

    #[test]
    fn rejects_heartbeat_longer_than_lease() {
        let error = WorkerConfig::from_values(WorkerConfigInput {
            heartbeat_secs: Some("30"),
            lease_secs: Some("30"),
            ..database_input()
        })
        .err()
        .expect("unsafe lease timing should fail");
        assert!(error.to_string().contains("less than"));
    }
}
