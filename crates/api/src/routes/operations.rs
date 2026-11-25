use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderValue, header},
    response::IntoResponse,
};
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

pub async fn metrics(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
) -> Result<impl IntoResponse, ApiError> {
    auth.require_read("jobs:read")?;
    let metrics = state
        .operations
        .overview(auth.identity.workspace_id)
        .await?;
    let body = render_prometheus(&metrics);
    Ok((
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
        )],
        body,
    ))
}

fn render_prometheus(metrics: &OverviewMetrics) -> String {
    format!(
        concat!(
            "# HELP relayforge_jobs Jobs by durable state in the authenticated workspace.\n",
            "# TYPE relayforge_jobs gauge\n",
            "relayforge_jobs{{state=\"queued\"}} {}\n",
            "relayforge_jobs{{state=\"running\"}} {}\n",
            "relayforge_jobs{{state=\"succeeded\"}} {}\n",
            "relayforge_jobs{{state=\"dead_letter\"}} {}\n",
            "relayforge_jobs{{state=\"cancelled\"}} {}\n",
            "relayforge_jobs{{state=\"retry_scheduled\"}} {}\n",
            "# HELP relayforge_retry_attempts_total Persisted attempts after the first attempt.\n",
            "# TYPE relayforge_retry_attempts_total counter\n",
            "relayforge_retry_attempts_total {}\n",
            "# HELP relayforge_webhook_deliveries Webhook deliveries by terminal state.\n",
            "# TYPE relayforge_webhook_deliveries gauge\n",
            "relayforge_webhook_deliveries{{state=\"delivered\"}} {}\n",
            "relayforge_webhook_deliveries{{state=\"dead_letter\"}} {}\n",
            "# HELP relayforge_job_execution_milliseconds Average completed attempt duration.\n",
            "# TYPE relayforge_job_execution_milliseconds gauge\n",
            "relayforge_job_execution_milliseconds {}\n"
        ),
        metrics.queued_jobs,
        metrics.running_jobs,
        metrics.succeeded_jobs,
        metrics.dead_letter_jobs,
        metrics.cancelled_jobs,
        metrics.retry_scheduled_jobs,
        metrics.retry_attempts,
        metrics.webhook_delivered,
        metrics.webhook_failed,
        metrics.average_execution_ms.unwrap_or(0.0),
    )
}

#[cfg(test)]
mod tests {
    use relayforge_storage::OverviewMetrics;

    use super::render_prometheus;

    #[test]
    fn renders_prometheus_metrics_without_workspace_labels() {
        let output = render_prometheus(&OverviewMetrics {
            total_jobs: 8,
            queued_jobs: 2,
            running_jobs: 1,
            succeeded_jobs: 3,
            dead_letter_jobs: 1,
            cancelled_jobs: 0,
            retry_scheduled_jobs: 1,
            retry_attempts: 4,
            webhook_delivered: 5,
            webhook_failed: 2,
            average_execution_ms: Some(12.5),
        });
        assert!(output.contains("relayforge_jobs{state=\"queued\"} 2"));
        assert!(output.contains("relayforge_retry_attempts_total 4"));
        assert!(!output.contains("workspace="));
    }
}
