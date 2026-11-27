mod health;
mod jobs;
mod operations;
mod webhooks;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    middleware,
    routing::{get, post},
};
use tower_http::{
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer},
    trace::TraceLayer,
};

use crate::{auth, state::AppState};

pub fn router(state: AppState) -> Router {
    let protected = Router::new()
        .route("/api/v1/overview", get(operations::overview))
        .route("/api/v1/metrics", get(operations::metrics))
        .route("/api/v1/workers", get(operations::workers))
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
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/me", get(auth::me))
        .route(
            "/api/v1/account",
            get(auth::profile)
                .put(auth::update_profile)
                .delete(auth::delete_account),
        )
        .route("/api/v1/account/password", post(auth::change_password))
        .route(
            "/api/v1/account/sessions",
            get(auth::sessions).delete(auth::revoke_other_sessions),
        )
        .route(
            "/api/v1/workspaces",
            post(auth::create_workspace).get(auth::me),
        )
        .route(
            "/api/v1/workspace/members",
            post(auth::invite_member).get(auth::list_members),
        )
        .route(
            "/api/v1/workspace/members/{id}",
            post(auth::change_member_role).delete(auth::remove_member),
        )
        .route(
            "/api/v1/api-keys",
            post(auth::create_api_key).get(auth::list_api_keys),
        )
        .route("/api/v1/api-keys/{id}/revoke", post(auth::revoke_api_key))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    Router::new()
        .route("/health/live", get(health::live))
        .route("/health/ready", get(health::ready))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/register", post(auth::register))
        .merge(protected)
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
            webhooks: relayforge_storage::WebhookRepository::new(pool.clone()),
            webhook_cipher: relayforge_webhook::SecretCipher::from_hex(&"11".repeat(32))
                .expect("test key"),
            allow_private_webhooks: false,
            security: relayforge_storage::SecurityRepository::new(pool.clone()),
            secure_cookies: false,
            operations: relayforge_storage::OperationsRepository::new(pool),
            registration_enabled: true,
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

    #[tokio::test]
    async fn operational_routes_reject_unauthenticated_requests() {
        let response = test_router()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/jobs")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("router response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
