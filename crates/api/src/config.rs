use std::{env, net::SocketAddr};

use anyhow::{Context, Result, ensure};

const DEFAULT_API_ADDR: &str = "127.0.0.1:3000";
const DEFAULT_APP_ENV: &str = "development";
const DEFAULT_DATABASE_MAX_CONNECTIONS: u32 = 10;

#[derive(Clone, PartialEq, Eq)]
pub struct ApiConfig {
    pub app_env: String,
    pub api_addr: SocketAddr,
    pub database_url: String,
    pub database_max_connections: u32,
}

impl ApiConfig {
    pub fn from_env() -> Result<Self> {
        dotenvy::dotenv().ok();

        Self::from_values(
            env::var("APP_ENV").ok().as_deref(),
            env::var("API_ADDR").ok().as_deref(),
            env::var("DATABASE_URL").ok().as_deref(),
            env::var("DATABASE_MAX_CONNECTIONS").ok().as_deref(),
        )
    }

    pub fn from_values(
        app_env: Option<&str>,
        api_addr: Option<&str>,
        database_url: Option<&str>,
        database_max_connections: Option<&str>,
    ) -> Result<Self> {
        let app_env = app_env.unwrap_or(DEFAULT_APP_ENV).trim();
        ensure!(!app_env.is_empty(), "APP_ENV must not be empty");

        let raw_addr = api_addr.unwrap_or(DEFAULT_API_ADDR).trim();
        let api_addr = raw_addr.parse::<SocketAddr>().with_context(|| {
            format!(
                "API_ADDR must be a valid socket address such as 127.0.0.1:3000; got `{raw_addr}`"
            )
        })?;
        let database_url = database_url.context("DATABASE_URL is required")?.trim();
        ensure!(
            database_url.starts_with("postgres://") || database_url.starts_with("postgresql://"),
            "DATABASE_URL must be a PostgreSQL connection URL"
        );
        let database_max_connections = match database_max_connections {
            Some(value) => value.trim().parse::<u32>().with_context(|| {
                format!("DATABASE_MAX_CONNECTIONS must be a positive integer; got `{value}`")
            })?,
            None => DEFAULT_DATABASE_MAX_CONNECTIONS,
        };
        ensure!(
            database_max_connections > 0,
            "DATABASE_MAX_CONNECTIONS must be greater than zero"
        );

        Ok(Self {
            app_env: app_env.to_owned(),
            api_addr,
            database_url: database_url.to_owned(),
            database_max_connections,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ApiConfig;

    #[test]
    fn uses_development_defaults() {
        let config = ApiConfig::from_values(None, None, Some("postgres://localhost/test"), None)
            .expect("defaults should be valid");

        assert_eq!(config.app_env, "development");
        assert_eq!(config.api_addr.to_string(), "127.0.0.1:3000");
    }

    #[test]
    fn rejects_invalid_socket_address() {
        let error = ApiConfig::from_values(
            None,
            Some("localhost:not-a-port"),
            Some("postgres://localhost/test"),
            None,
        )
        .err()
        .expect("invalid address should fail");

        assert!(error.to_string().contains("API_ADDR"));
    }

    #[test]
    fn requires_postgresql_database_url() {
        let error = ApiConfig::from_values(None, None, Some("sqlite://test.db"), None)
            .err()
            .expect("non-PostgreSQL URL should fail");

        assert!(error.to_string().contains("PostgreSQL"));
    }
}
