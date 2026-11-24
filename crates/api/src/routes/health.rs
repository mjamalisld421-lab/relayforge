use axum::Json;
use relayforge_shared::models::HealthResponse;

pub async fn live() -> Json<HealthResponse> {
    Json(HealthResponse::ok("relayforge-api"))
}
