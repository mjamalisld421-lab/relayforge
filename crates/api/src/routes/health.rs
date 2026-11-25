use axum::{Json, extract::State};
use relayforge_shared::models::HealthResponse;

use crate::{error::ApiError, state::AppState};

pub async fn live() -> Json<HealthResponse> {
    Json(HealthResponse::ok("relayforge-api"))
}

pub async fn ready(State(state): State<AppState>) -> Result<Json<HealthResponse>, ApiError> {
    state.jobs.ping().await.map_err(|error| {
        tracing::warn!(error = %error, "readiness dependency check failed");
        ApiError::ServiceUnavailable
    })?;
    Ok(Json(HealthResponse::ok("relayforge-api")))
}
