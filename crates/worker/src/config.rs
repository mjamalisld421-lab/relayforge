use std::{env, time::Duration};

use anyhow::{Context, Result, ensure};

const DEFAULT_APP_ENV: &str = "development";
const DEFAULT_HEARTBEAT_SECS: u64 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerConfig {
    pub app_env: String,
    pub heartbeat_interval: Duration,
}

impl WorkerConfig {
    pub fn from_env() -> Result<Self> {
        dotenvy::dotenv().ok();

        Self::from_values(
            env::var("APP_ENV").ok().as_deref(),
            env::var("WORKER_HEARTBEAT_SECS").ok().as_deref(),
        )
    }

    pub fn from_values(app_env: Option<&str>, heartbeat_secs: Option<&str>) -> Result<Self> {
        let app_env = app_env.unwrap_or(DEFAULT_APP_ENV).trim();
        ensure!(!app_env.is_empty(), "APP_ENV must not be empty");

        let seconds = match heartbeat_secs {
            Some(value) => value.trim().parse::<u64>().with_context(|| {
                format!("WORKER_HEARTBEAT_SECS must be a positive integer; got `{value}`")
            })?,
            None => DEFAULT_HEARTBEAT_SECS,
        };
        ensure!(
            seconds > 0,
            "WORKER_HEARTBEAT_SECS must be greater than zero"
        );

        Ok(Self {
            app_env: app_env.to_owned(),
            heartbeat_interval: Duration::from_secs(seconds),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::WorkerConfig;

    #[test]
    fn uses_default_heartbeat_configuration() {
        let config = WorkerConfig::from_values(None, None).expect("defaults should be valid");

        assert_eq!(config.app_env, "development");
        assert_eq!(config.heartbeat_interval, Duration::from_secs(5));
    }

    #[test]
    fn accepts_valid_environment_configuration() {
        let config =
            WorkerConfig::from_values(Some("test"), Some("12")).expect("valid values should parse");

        assert_eq!(config.app_env, "test");
        assert_eq!(config.heartbeat_interval, Duration::from_secs(12));
    }

    #[test]
    fn rejects_invalid_heartbeat_interval() {
        let error = WorkerConfig::from_values(None, Some("often"))
            .expect_err("non-numeric interval should fail");

        assert!(error.to_string().contains("positive integer"));
    }

    #[test]
    fn rejects_zero_heartbeat_interval() {
        let error =
            WorkerConfig::from_values(None, Some("0")).expect_err("zero interval should fail");

        assert!(error.to_string().contains("greater than zero"));
    }
}
