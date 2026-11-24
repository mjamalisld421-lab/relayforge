use axum::{Json, extract::State};
use relayforge_shared::models::HealthResponse;

use crate::{error::ApiError, state::AppState};

pub async fn live() -> Json<HealthResponse> {
    Json(HealthResponse::ok("relayforge-api"))
}

pub async fn ready(State(state): State<AppState>) -> Result<Json<HealthResponse>, ApiError> {
    state.jobs.ping().await?;
    Ok(Json(HealthResponse::ok("relayforge-api")))
}
