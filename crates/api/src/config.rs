use std::{env, net::SocketAddr};

use anyhow::{Context, Result, ensure};

const DEFAULT_API_ADDR: &str = "127.0.0.1:3000";
const DEFAULT_APP_ENV: &str = "development";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiConfig {
    pub app_env: String,
    pub api_addr: SocketAddr,
}

impl ApiConfig {
    pub fn from_env() -> Result<Self> {
        dotenvy::dotenv().ok();

        Self::from_values(
            env::var("APP_ENV").ok().as_deref(),
            env::var("API_ADDR").ok().as_deref(),
        )
    }

    pub fn from_values(app_env: Option<&str>, api_addr: Option<&str>) -> Result<Self> {
        let app_env = app_env.unwrap_or(DEFAULT_APP_ENV).trim();
        ensure!(!app_env.is_empty(), "APP_ENV must not be empty");

        let raw_addr = api_addr.unwrap_or(DEFAULT_API_ADDR).trim();
        let api_addr = raw_addr.parse::<SocketAddr>().with_context(|| {
            format!(
                "API_ADDR must be a valid socket address such as 127.0.0.1:3000; got `{raw_addr}`"
            )
        })?;

        Ok(Self {
            app_env: app_env.to_owned(),
            api_addr,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ApiConfig;

    #[test]
    fn uses_development_defaults() {
        let config = ApiConfig::from_values(None, None).expect("defaults should be valid");

        assert_eq!(config.app_env, "development");
        assert_eq!(config.api_addr.to_string(), "127.0.0.1:3000");
    }

    #[test]
    fn rejects_invalid_socket_address() {
        let error = ApiConfig::from_values(None, Some("localhost:not-a-port"))
            .expect_err("invalid address should fail");

        assert!(error.to_string().contains("API_ADDR"));
    }
}
