use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use relayforge_shared::models::{
    WebhookDelivery, WebhookDeliveryAttempt, WebhookEndpoint, WebhookEvent,
};
use relayforge_storage::{CreateEndpoint, PublishEvent};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{auth::AuthContext, error::ApiError, state::AppState};

#[derive(Debug, Deserialize)]
pub struct EndpointRequest {
    pub name: String,
    pub url: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    pub event_types: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct CreatedEndpointResponse {
    pub endpoint: WebhookEndpoint,
    pub signing_secret: String,
}

#[derive(Debug, Serialize)]
pub struct RotatedSecretResponse {
    pub endpoint: WebhookEndpoint,
    pub signing_secret: String,
}

#[derive(Debug, Deserialize)]
pub struct PublishEventRequest {
    pub event_id: String,
    pub event_type: String,
    pub data: Value,
    #[serde(default = "default_delivery_attempts")]
    pub max_attempts: i32,
}

#[derive(Debug, Serialize)]
pub struct PublishEventResponse {
    pub event: WebhookEvent,
    pub deliveries: Vec<WebhookDelivery>,
    pub existing: bool,
}

#[derive(Debug, Deserialize)]
pub struct DeliveryListQuery {
    #[serde(default = "default_limit")]
    pub limit: i64,
}

pub async fn create_endpoint(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Json(request): Json<EndpointRequest>,
) -> Result<(StatusCode, Json<CreatedEndpointResponse>), ApiError> {
    auth.require_write("webhooks:write")?;
    require_outbound_webhooks(&state, auth.identity.workspace_id).await?;
    validate_endpoint(&state, &request).await?;
    let secret = relayforge_webhook::generate_signing_secret();
    let encrypted = state
        .webhook_cipher
        .encrypt(secret.as_bytes())
        .map_err(|error| ApiError::Validation(error.to_string()))?;
    let endpoint = state
        .webhooks
        .create_endpoint(CreateEndpoint {
            id: Uuid::now_v7(),
            workspace_id: auth.identity.workspace_id,
            name: request.name.trim().to_owned(),
            url: request.url.trim().to_owned(),
            enabled: request.enabled,
            event_types: request.event_types,
            encrypted_secret: encrypted.ciphertext,
            secret_nonce: encrypted.nonce,
        })
        .await?;
    state
        .security
        .audit(
            &auth.identity,
            "webhook_endpoint.create",
            "webhook_endpoint",
            Some(&endpoint.id.to_string()),
            serde_json::json!({"name": endpoint.name}),
        )
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedEndpointResponse {
            endpoint,
            signing_secret: secret,
        }),
    ))
}

pub async fn list_endpoints(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<Vec<WebhookEndpoint>>, ApiError> {
    auth.require_read("webhooks:read")?;
    Ok(Json(
        state
            .webhooks
            .list_endpoints(auth.identity.workspace_id)
            .await?,
    ))
}

pub async fn get_endpoint(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<WebhookEndpoint>, ApiError> {
    auth.require_read("webhooks:read")?;
    state
        .webhooks
        .get_endpoint(auth.identity.workspace_id, id)
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

pub async fn update_endpoint(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
    Json(request): Json<EndpointRequest>,
) -> Result<Json<WebhookEndpoint>, ApiError> {
    auth.require_write("webhooks:write")?;
    require_outbound_webhooks(&state, auth.identity.workspace_id).await?;
    validate_endpoint(&state, &request).await?;
    state
        .webhooks
        .update_endpoint(
            auth.identity.workspace_id,
            id,
            request.name.trim(),
            request.url.trim(),
            request.enabled,
            &request.event_types,
        )
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

pub async fn delete_endpoint(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    auth.require_write("webhooks:write")?;
    if state
        .webhooks
        .archive_endpoint(auth.identity.workspace_id, id)
        .await?
    {
        state
            .security
            .audit(
                &auth.identity,
                "webhook_endpoint.archive",
                "webhook_endpoint",
                Some(&id.to_string()),
                serde_json::json!({}),
            )
            .await?;
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

pub async fn rotate_secret(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<RotatedSecretResponse>, ApiError> {
    auth.require_write("webhooks:write")?;
    let secret = relayforge_webhook::generate_signing_secret();
    let encrypted = state
        .webhook_cipher
        .encrypt(secret.as_bytes())
        .map_err(|error| ApiError::Validation(error.to_string()))?;
    let endpoint = state
        .webhooks
        .rotate_secret(
            auth.identity.workspace_id,
            id,
            &encrypted.ciphertext,
            &encrypted.nonce,
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    state
        .security
        .audit(
            &auth.identity,
            "webhook_endpoint.rotate_secret",
            "webhook_endpoint",
            Some(&id.to_string()),
            serde_json::json!({"secret_version": endpoint.secret_version}),
        )
        .await?;
    Ok(Json(RotatedSecretResponse {
        endpoint,
        signing_secret: secret,
    }))
}

pub async fn publish_event(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Json(request): Json<PublishEventRequest>,
) -> Result<(StatusCode, Json<PublishEventResponse>), ApiError> {
    auth.require_write("events:publish")?;
    require_outbound_webhooks(&state, auth.identity.workspace_id).await?;
    validate_event(&request)?;
    let event_id = request.event_id.trim().to_owned();
    let event_type = request.event_type.trim().to_owned();
    let payload_bytes = serde_json::to_vec(&serde_json::json!({
        "event_id": event_id,
        "event_type": event_type,
        "data": request.data,
    }))
    .map_err(|_| ApiError::Validation("event data must be valid JSON".to_owned()))?;
    if payload_bytes.len() > 1024 * 1024 {
        return Err(ApiError::Validation(
            "event payload must not exceed 1 MiB".to_owned(),
        ));
    }
    let data = request.data;
    let outcome = state
        .webhooks
        .publish(PublishEvent {
            id: Uuid::now_v7(),
            workspace_id: auth.identity.workspace_id,
            event_id,
            event_type,
            data,
            payload_bytes,
            max_attempts: request.max_attempts,
        })
        .await?;
    let status = if outcome.existing {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((
        status,
        Json(PublishEventResponse {
            event: outcome.event,
            deliveries: outcome.deliveries,
            existing: outcome.existing,
        }),
    ))
}

async fn require_outbound_webhooks(state: &AppState, workspace_id: Uuid) -> Result<(), ApiError> {
    if state
        .security
        .outbound_webhooks_enabled(workspace_id)
        .await?
    {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

pub async fn list_deliveries(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Query(query): Query<DeliveryListQuery>,
) -> Result<Json<Vec<WebhookDelivery>>, ApiError> {
    auth.require_read("webhooks:read")?;
    if !(1..=100).contains(&query.limit) {
        return Err(ApiError::Validation(
            "limit must be between 1 and 100".to_owned(),
        ));
    }
    Ok(Json(
        state
            .webhooks
            .list_deliveries(auth.identity.workspace_id, query.limit)
            .await?,
    ))
}

pub async fn get_delivery(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<WebhookDelivery>, ApiError> {
    auth.require_read("webhooks:read")?;
    state
        .webhooks
        .get_delivery(auth.identity.workspace_id, id)
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

pub async fn delivery_attempts(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<WebhookDeliveryAttempt>>, ApiError> {
    auth.require_read("webhooks:read")?;
    if state
        .webhooks
        .get_delivery(auth.identity.workspace_id, id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }
    Ok(Json(
        state
            .webhooks
            .delivery_attempts(auth.identity.workspace_id, id)
            .await?,
    ))
}

pub async fn replay_delivery(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<WebhookDelivery>), ApiError> {
    auth.require_write("webhooks:write")?;
    if let Some(delivery) = state
        .webhooks
        .replay_delivery(auth.identity.workspace_id, id, 5)
        .await?
    {
        state
            .security
            .audit(
                &auth.identity,
                "webhook_delivery.replay",
                "webhook_delivery",
                Some(&id.to_string()),
                serde_json::json!({"new_delivery_id": delivery.id}),
            )
            .await?;
        return Ok((StatusCode::CREATED, Json(delivery)));
    }
    if state
        .webhooks
        .get_delivery(auth.identity.workspace_id, id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }
    Err(ApiError::Conflict(
        "only dead-letter deliveries can be replayed".to_owned(),
    ))
}

async fn validate_endpoint(state: &AppState, request: &EndpointRequest) -> Result<(), ApiError> {
    if request.name.trim().is_empty() || request.name.trim().len() > 100 {
        return Err(ApiError::Validation(
            "name must contain 1 to 100 characters".to_owned(),
        ));
    }
    if request.event_types.is_empty() || request.event_types.len() > 100 {
        return Err(ApiError::Validation(
            "event_types must contain 1 to 100 values".to_owned(),
        ));
    }
    for event_type in &request.event_types {
        validate_event_type(event_type)?;
    }
    relayforge_webhook::validate_url(request.url.trim(), state.allow_private_webhooks)
        .await
        .map_err(|error| ApiError::Validation(error.to_string()))
}

fn validate_event(request: &PublishEventRequest) -> Result<(), ApiError> {
    if request.event_id.trim().is_empty() || request.event_id.trim().len() > 255 {
        return Err(ApiError::Validation(
            "event_id must contain 1 to 255 characters".to_owned(),
        ));
    }
    validate_event_type(&request.event_type)?;
    if !(1..=100).contains(&request.max_attempts) {
        return Err(ApiError::Validation(
            "max_attempts must be between 1 and 100".to_owned(),
        ));
    }
    Ok(())
}

fn validate_event_type(value: &str) -> Result<(), ApiError> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 150
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(ApiError::Validation(
            "event types must contain 1 to 150 letters, numbers, dots, underscores, or hyphens"
                .to_owned(),
        ));
    }
    Ok(())
}

const fn enabled_by_default() -> bool {
    true
}
const fn default_delivery_attempts() -> i32 {
    5
}
const fn default_limit() -> i64 {
    25
}
