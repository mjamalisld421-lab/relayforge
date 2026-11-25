use axum::{Extension, Json, extract::State};
use relayforge_storage::{OverviewMetrics, WorkerView};

use crate::{auth::AuthContext, error::ApiError, state::AppState};

pub async fn overview(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<OverviewMetrics>, ApiError> {
    auth.require_read("jobs:read")?;
    Ok(Json(
        state
            .operations
            .overview(auth.identity.workspace_id)
            .await?,
    ))
}
pub async fn workers(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<Vec<WorkerView>>, ApiError> {
    auth.require_read("jobs:read")?;
    Ok(Json(state.operations.workers().await?))
}
