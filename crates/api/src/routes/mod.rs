mod health;
mod jobs;
mod webhooks;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{get, post},
};
use tower_http::{
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer},
    trace::TraceLayer,
};

use crate::state::AppState;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health/live", get(health::live))
        .route("/health/ready", get(health::ready))
        .route("/api/v1/jobs", post(jobs::create).get(jobs::list))
        .route("/api/v1/jobs/{id}", get(jobs::get))
        .route("/api/v1/jobs/{id}/attempts", get(jobs::attempts))
        .route("/api/v1/jobs/{id}/cancel", post(jobs::cancel))
        .route("/api/v1/jobs/{id}/retry", post(jobs::retry))
        .route(
            "/api/v1/webhook-endpoints",
            post(webhooks::create_endpoint).get(webhooks::list_endpoints),
        )
        .route(
            "/api/v1/webhook-endpoints/{id}",
            get(webhooks::get_endpoint)
                .put(webhooks::update_endpoint)
                .delete(webhooks::delete_endpoint),
        )
        .route(
            "/api/v1/webhook-endpoints/{id}/rotate-secret",
            post(webhooks::rotate_secret),
        )
        .route("/api/v1/events", post(webhooks::publish_event))
        .route("/api/v1/webhook-deliveries", get(webhooks::list_deliveries))
        .route(
            "/api/v1/webhook-deliveries/{id}",
            get(webhooks::get_delivery),
        )
        .route(
            "/api/v1/webhook-deliveries/{id}/attempts",
            get(webhooks::delivery_attempts),
        )
        .route(
            "/api/v1/webhook-deliveries/{id}/replay",
            post(webhooks::replay_delivery),
        )
        .with_state(state)
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(TraceLayer::new_for_http())
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
}

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        http::{Request, StatusCode, header},
    };
    use http_body_util::BodyExt;
    use relayforge_shared::models::HealthResponse;
    use tower::ServiceExt;

    use super::router;
    use crate::state::AppState;
    use relayforge_storage::{JobRepository, connect_lazy};

    fn test_router() -> axum::Router {
        let pool = connect_lazy("postgres://localhost/relayforge_test", 1)
            .expect("test database URL should parse");
        router(AppState {
            jobs: JobRepository::new(pool.clone()),
            webhooks: relayforge_storage::WebhookRepository::new(pool),
            webhook_cipher: relayforge_webhook::SecretCipher::from_hex(&"11".repeat(32))
                .expect("test key"),
            allow_private_webhooks: false,
        })
    }

    #[tokio::test]
    async fn liveness_returns_expected_json() {
        let response = test_router()
            .oneshot(
                Request::builder()
                    .uri("/health/live")
                    .body(Body::empty())
                    .expect("request should build"),
            )
            .await
            .expect("router should respond");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE),
            Some(&header::HeaderValue::from_static("application/json"))
        );

        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body should be readable")
            .to_bytes();
        let body: HealthResponse =
            serde_json::from_slice(&bytes).expect("body should be valid health JSON");

        assert_eq!(body, HealthResponse::ok("relayforge-api"));
    }

    #[tokio::test]
    async fn unknown_route_returns_not_found() {
        let response = test_router()
            .oneshot(
                Request::builder()
                    .uri("/does-not-exist")
                    .body(Body::empty())
                    .expect("request should build"),
            )
            .await
            .expect("router should respond");

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
