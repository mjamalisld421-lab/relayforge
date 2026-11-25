use axum::{Json, http::StatusCode, response::IntoResponse};
use relayforge_storage::StorageError;
use serde::Serialize;

#[derive(Debug)]
pub enum ApiError {
    Validation(String),
    NotFound,
    Conflict(String),
    IdempotencyConflict,
    Unauthorized,
    Forbidden,
    RateLimited,
    ServiceUnavailable,
    QuotaExceeded(String),
    Internal,
    Storage(StorageError),
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: ErrorDetails,
}

#[derive(Debug, Serialize)]
struct ErrorDetails {
    code: &'static str,
    message: String,
}

impl From<StorageError> for ApiError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::IdempotencyConflict => Self::IdempotencyConflict,
            StorageError::EventConflict => {
                Self::Conflict("event_id was already used for a different event".to_owned())
            }
            StorageError::QuotaExceeded(message) => Self::QuotaExceeded(message.to_owned()),
            StorageError::Conflict(message) => Self::Conflict(message.to_owned()),
            other => Self::Storage(other),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let (status, code, message) = match self {
            Self::Validation(message) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "VALIDATION_ERROR",
                message,
            ),
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                "NOT_FOUND",
                "resource was not found".to_owned(),
            ),
            Self::Conflict(message) => (StatusCode::CONFLICT, "INVALID_TRANSITION", message),
            Self::IdempotencyConflict => (
                StatusCode::CONFLICT,
                "IDEMPOTENCY_CONFLICT",
                "idempotency key was already used for a different request".to_owned(),
            ),
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "authentication is required or credentials are invalid".to_owned(),
            ),
            Self::Forbidden => (
                StatusCode::FORBIDDEN,
                "FORBIDDEN",
                "this identity is not permitted to perform the operation".to_owned(),
            ),
            Self::RateLimited => (
                StatusCode::TOO_MANY_REQUESTS,
                "RATE_LIMITED",
                "request limit exceeded; retry later".to_owned(),
            ),
            Self::ServiceUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_UNAVAILABLE",
                "a required service is unavailable".to_owned(),
            ),
            Self::QuotaExceeded(message) => {
                (StatusCode::TOO_MANY_REQUESTS, "QUOTA_EXCEEDED", message)
            }
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL_ERROR",
                "an internal error occurred".to_owned(),
            ),
            Self::Storage(error) => {
                tracing::error!(error = ?error, "database operation failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "INTERNAL_ERROR",
                    "an internal error occurred".to_owned(),
                )
            }
        };

        (
            status,
            Json(ErrorBody {
                error: ErrorDetails { code, message },
            }),
        )
            .into_response()
    }
}
