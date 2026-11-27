use std::str::FromStr;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Duration, Utc};
use relayforge_shared::models::{Job, JobAttempt, JobStatus};
use relayforge_storage::{CreateJobOutcome, JobListFilter, NewJob};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{auth::AuthContext, error::ApiError, state::AppState};

const DEFAULT_QUEUE: &str = "default";
const DEFAULT_MAX_ATTEMPTS: i32 = 3;
const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
const MAX_SCHEDULING_DAYS: i64 = 30;

#[derive(Debug, Deserialize)]
pub struct CreateJobRequest {
    pub job_type: String,
    #[serde(default = "default_queue")]
    pub queue_name: String,
    pub payload: Value,
    #[serde(default)]
    pub priority: i16,
    pub scheduled_at: Option<DateTime<Utc>>,
    #[serde(default = "default_max_attempts")]
    pub max_attempts: i32,
}

#[derive(Debug, Deserialize)]
pub struct ListJobsQuery {
    pub status: Option<String>,
    pub queue_name: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: i64,
    #[serde(default)]
    pub offset: i64,
}

#[derive(Debug, Serialize)]
pub struct JobListResponse {
    pub items: Vec<Job>,
    pub limit: i64,
    pub offset: i64,
}

pub async fn create(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    headers: HeaderMap,
    Json(request): Json<CreateJobRequest>,
) -> Result<(StatusCode, Json<Job>), ApiError> {
    auth.require_write("jobs:write")?;
    validate_create_request(&request)?;
    let idempotency_key = parse_idempotency_key(&headers)?;
    let fingerprint = idempotency_key.as_ref().map(|_| {
        NewJob::fingerprint(
            request.job_type.trim(),
            request.queue_name.trim(),
            &request.payload,
            request.priority,
            request.scheduled_at,
            request.max_attempts,
        )
    });
    let new_job = NewJob {
        id: Uuid::now_v7(),
        workspace_id: auth.identity.workspace_id,
        job_type: request.job_type.trim().to_owned(),
        queue_name: request.queue_name.trim().to_owned(),
        payload: request.payload,
        priority: request.priority,
        scheduled_at: request.scheduled_at,
        max_attempts: request.max_attempts,
        idempotency_key,
        request_fingerprint: fingerprint,
    };

    match state.jobs.create(new_job).await? {
        CreateJobOutcome::Created(job) => Ok((StatusCode::CREATED, Json(job))),
        CreateJobOutcome::Existing(job) => Ok((StatusCode::OK, Json(job))),
    }
}

pub async fn list(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Query(query): Query<ListJobsQuery>,
) -> Result<Json<JobListResponse>, ApiError> {
    auth.require_read("jobs:read")?;
    if !(1..=100).contains(&query.limit) {
        return Err(ApiError::Validation(
            "limit must be between 1 and 100".to_owned(),
        ));
    }
    if query.offset < 0 {
        return Err(ApiError::Validation(
            "offset must not be negative".to_owned(),
        ));
    }
    let status = query
        .status
        .as_deref()
        .map(JobStatus::from_str)
        .transpose()
        .map_err(|error| ApiError::Validation(error.to_string()))?;
    let queue_name = query
        .queue_name
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let filter = JobListFilter {
        workspace_id: auth.identity.workspace_id,
        status,
        queue_name,
        limit: query.limit,
        offset: query.offset,
    };
    let items = state.jobs.list(&filter).await?;
    Ok(Json(JobListResponse {
        items,
        limit: query.limit,
        offset: query.offset,
    }))
}

pub async fn get(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<Job>, ApiError> {
    auth.require_read("jobs:read")?;
    state
        .jobs
        .get(auth.identity.workspace_id, id)
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

pub async fn attempts(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<JobAttempt>>, ApiError> {
    auth.require_read("jobs:read")?;
    if state
        .jobs
        .get(auth.identity.workspace_id, id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }
    Ok(Json(
        state.jobs.attempts(auth.identity.workspace_id, id).await?,
    ))
}

pub async fn cancel(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<Job>, ApiError> {
    auth.require_write("jobs:write")?;
    if let Some(job) = state
        .jobs
        .request_cancel(auth.identity.workspace_id, id)
        .await?
    {
        state
            .security
            .audit(
                &auth.identity,
                "job.cancel",
                "job",
                Some(&id.to_string()),
                serde_json::json!({}),
            )
            .await?;
        return Ok(Json(job));
    }
    if state
        .jobs
        .get(auth.identity.workspace_id, id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }
    Err(ApiError::Conflict(
        "only queued, retry-scheduled, or running jobs can be cancelled".to_owned(),
    ))
}

pub async fn retry(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthContext>,
    Path(id): Path<Uuid>,
) -> Result<Json<Job>, ApiError> {
    auth.require_write("jobs:write")?;
    if let Some(job) = state
        .jobs
        .retry_dead_letter(auth.identity.workspace_id, id)
        .await?
    {
        state
            .security
            .audit(
                &auth.identity,
                "job.retry",
                "job",
                Some(&id.to_string()),
                serde_json::json!({}),
            )
            .await?;
        return Ok(Json(job));
    }
    if state
        .jobs
        .get(auth.identity.workspace_id, id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }
    Err(ApiError::Conflict(
        "only dead-letter jobs with remaining retry capacity can be retried".to_owned(),
    ))
}

fn validate_create_request(request: &CreateJobRequest) -> Result<(), ApiError> {
    validate_identifier("job_type", &request.job_type)?;
    validate_identifier("queue_name", &request.queue_name)?;
    if !(-100..=100).contains(&request.priority) {
        return Err(ApiError::Validation(
            "priority must be between -100 and 100".to_owned(),
        ));
    }
    if !(1..=5).contains(&request.max_attempts) {
        return Err(ApiError::Validation(
            "max_attempts must be between 1 and 5".to_owned(),
        ));
    }
    if request
        .scheduled_at
        .is_some_and(|value| value > Utc::now() + Duration::days(MAX_SCHEDULING_DAYS))
    {
        return Err(ApiError::Validation(format!(
            "scheduled_at must be within {MAX_SCHEDULING_DAYS} days"
        )));
    }
    let payload_size = serde_json::to_vec(&request.payload)
        .map_err(|_| ApiError::Validation("payload must be valid JSON".to_owned()))?
        .len();
    if payload_size > MAX_PAYLOAD_BYTES {
        return Err(ApiError::Validation(format!(
            "payload must not exceed {MAX_PAYLOAD_BYTES} bytes"
        )));
    }
    Ok(())
}

fn validate_identifier(name: &str, value: &str) -> Result<(), ApiError> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 100 {
        return Err(ApiError::Validation(format!(
            "{name} must contain 1 to 100 characters"
        )));
    }
    if !trimmed
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(ApiError::Validation(format!(
            "{name} may contain only letters, numbers, dots, underscores, and hyphens"
        )));
    }
    Ok(())
}

fn parse_idempotency_key(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    let Some(value) = headers.get("idempotency-key") else {
        return Ok(None);
    };
    let key = value
        .to_str()
        .map_err(|_| ApiError::Validation("Idempotency-Key must be valid ASCII".to_owned()))?
        .trim();
    if key.is_empty() || key.len() > 255 {
        return Err(ApiError::Validation(
            "Idempotency-Key must contain 1 to 255 characters".to_owned(),
        ));
    }
    Ok(Some(key.to_owned()))
}

fn default_queue() -> String {
    DEFAULT_QUEUE.to_owned()
}

const fn default_max_attempts() -> i32 {
    DEFAULT_MAX_ATTEMPTS
}

const fn default_limit() -> i64 {
    25
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{CreateJobRequest, validate_create_request};

    #[test]
    fn rejects_invalid_job_type() {
        let request = CreateJobRequest {
            job_type: "shell command".to_owned(),
            queue_name: "default".to_owned(),
            payload: json!({}),
            priority: 0,
            scheduled_at: None,
            max_attempts: 3,
        };

        assert!(validate_create_request(&request).is_err());
    }
}
