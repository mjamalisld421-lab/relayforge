use serde::{Deserialize, Serialize};

/// Liveness response returned by a RelayForge service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub service: String,
    pub status: String,
}

impl HealthResponse {
    #[must_use]
    pub fn ok(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            status: "ok".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::HealthResponse;

    #[test]
    fn constructs_an_ok_response() {
        let response = HealthResponse::ok("relayforge-api");

        assert_eq!(response.service, "relayforge-api");
        assert_eq!(response.status, "ok");
    }
}
