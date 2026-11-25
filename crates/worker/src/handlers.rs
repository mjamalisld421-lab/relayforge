use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc, time::Duration};

use relayforge_storage::{RecordDeliveryAttempt, WebhookRepository};
use relayforge_webhook::{DeliveryRequest, EncryptedSecret, SecretCipher};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub type HandlerFuture = Pin<Box<dyn Future<Output = Result<Value, HandlerError>> + Send>>;

#[derive(Debug, Clone, Copy)]
pub struct HandlerContext {
    pub attempt_number: i32,
    pub max_attempts: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandlerError {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
    pub retry_after: Option<Duration>,
}

impl HandlerError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: "INVALID_PAYLOAD",
            message: message.into(),
            retryable: false,
            retry_after: None,
        }
    }
}

pub trait JobHandler: Send + Sync {
    fn execute(&self, context: HandlerContext, payload: Value) -> HandlerFuture;
}

#[derive(Clone)]
pub struct HandlerRegistry {
    handlers: Arc<HashMap<&'static str, Arc<dyn JobHandler>>>,
}

impl HandlerRegistry {
    #[must_use]
    pub fn new(app_env: &str, webhook: Option<WebhookServices>) -> Self {
        let mut handlers: HashMap<&'static str, Arc<dyn JobHandler>> = HashMap::new();
        handlers.insert("report.generate", Arc::new(ReportGenerate));
        handlers.insert("data.transform", Arc::new(DataTransform));
        if let Some(webhook) = webhook {
            handlers.insert("webhook.deliver", Arc::new(WebhookDeliver(webhook)));
        }
        if app_env != "production" {
            handlers.insert("test.fail_once", Arc::new(FailOnce));
            handlers.insert("test.sleep", Arc::new(Sleep));
        }
        Self {
            handlers: Arc::new(handlers),
        }
    }

    #[must_use]
    pub fn get(&self, job_type: &str) -> Option<Arc<dyn JobHandler>> {
        self.handlers.get(job_type).cloned()
    }
}

#[derive(Clone)]
pub struct WebhookServices {
    pub repository: WebhookRepository,
    pub cipher: SecretCipher,
    pub allow_private_destinations: bool,
    pub timeout: Duration,
}

struct WebhookDeliver(WebhookServices);

#[derive(Deserialize)]
struct WebhookPayload {
    delivery_id: uuid::Uuid,
}

impl JobHandler for WebhookDeliver {
    fn execute(&self, context: HandlerContext, payload: Value) -> HandlerFuture {
        let services = self.0.clone();
        Box::pin(async move {
            let payload: WebhookPayload = serde_json::from_value(payload).map_err(|error| {
                HandlerError::invalid(format!("invalid webhook payload: {error}"))
            })?;
            let delivery = services
                .repository
                .delivery_context(payload.delivery_id)
                .await
                .map_err(|error| HandlerError {
                    code: "WEBHOOK_STORAGE_ERROR",
                    message: error.to_string(),
                    retryable: true,
                    retry_after: None,
                })?
                .ok_or_else(|| HandlerError {
                    code: "WEBHOOK_DELIVERY_NOT_FOUND",
                    message: "webhook delivery no longer exists or its endpoint is archived"
                        .to_owned(),
                    retryable: false,
                    retry_after: None,
                })?;
            let secret = services
                .cipher
                .decrypt(&EncryptedSecret {
                    ciphertext: delivery.encrypted_secret.clone(),
                    nonce: delivery.secret_nonce.clone(),
                })
                .map_err(|error| HandlerError {
                    code: "WEBHOOK_SECRET_ERROR",
                    message: error.to_string(),
                    retryable: false,
                    retry_after: None,
                })?;
            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| HandlerError::invalid("system clock is before the Unix epoch"))?
                .as_secs() as i64;
            let outcome = relayforge_webhook::deliver(DeliveryRequest {
                url: &delivery.endpoint_url,
                body: &delivery.payload_bytes,
                secret: &secret,
                timestamp,
                event_id: &delivery.external_event_id,
                delivery_id: delivery.delivery.id,
                allow_private_destinations: services.allow_private_destinations,
                timeout: services.timeout,
            })
            .await
            .map_err(|error| HandlerError {
                code: "WEBHOOK_DESTINATION_ERROR",
                message: error.to_string(),
                retryable: false,
                retry_after: None,
            })?;
            services
                .repository
                .record_attempt(RecordDeliveryAttempt {
                    delivery_id: delivery.delivery.id,
                    attempt_number: context.attempt_number,
                    max_attempts: context.max_attempts,
                    status_code: outcome.status_code,
                    succeeded: outcome.success,
                    retryable: outcome.retryable,
                    response_body: outcome.response_body.as_deref(),
                    error_message: outcome.error_message.as_deref(),
                })
                .await
                .map_err(|error| HandlerError {
                    code: "WEBHOOK_STORAGE_ERROR",
                    message: error.to_string(),
                    retryable: true,
                    retry_after: None,
                })?;
            if outcome.success {
                return Ok(json!({
                    "delivery_id": delivery.delivery.id,
                    "status_code": outcome.status_code
                }));
            }
            Err(HandlerError {
                code: "WEBHOOK_DELIVERY_FAILED",
                message: outcome
                    .error_message
                    .unwrap_or_else(|| "webhook delivery failed".to_owned()),
                retryable: outcome.retryable,
                retry_after: outcome.retry_after_seconds.map(Duration::from_secs),
            })
        })
    }
}

struct ReportGenerate;

#[derive(Deserialize)]
struct ReportPayload {
    values: Vec<f64>,
    #[serde(default)]
    format: ReportFormat,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReportFormat {
    #[default]
    Json,
    Csv,
}

impl JobHandler for ReportGenerate {
    fn execute(&self, _context: HandlerContext, payload: Value) -> HandlerFuture {
        Box::pin(async move {
            let payload: ReportPayload = serde_json::from_value(payload).map_err(|error| {
                HandlerError::invalid(format!("invalid report payload: {error}"))
            })?;
            if payload.values.is_empty() || payload.values.iter().any(|value| !value.is_finite()) {
                return Err(HandlerError::invalid(
                    "values must contain at least one finite number",
                ));
            }
            let count = payload.values.len();
            let sum: f64 = payload.values.iter().sum();
            let min = payload.values.iter().copied().fold(f64::INFINITY, f64::min);
            let max = payload
                .values
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            let average = sum / count as f64;
            Ok(match payload.format {
                ReportFormat::Json => json!({
                    "format": "json", "count": count, "sum": sum,
                    "min": min, "max": max, "average": average
                }),
                ReportFormat::Csv => json!({
                    "format": "csv",
                    "content": format!("count,sum,min,max,average\n{count},{sum},{min},{max},{average}\n")
                }),
            })
        })
    }
}

struct DataTransform;

#[derive(Deserialize)]
struct TransformPayload {
    records: Vec<Map<String, Value>>,
    operation: TransformOperation,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum TransformOperation {
    SelectFields { fields: Vec<String> },
    RenameField { from: String, to: String },
}

impl JobHandler for DataTransform {
    fn execute(&self, _context: HandlerContext, payload: Value) -> HandlerFuture {
        Box::pin(async move {
            let payload: TransformPayload = serde_json::from_value(payload).map_err(|error| {
                HandlerError::invalid(format!("invalid transform payload: {error}"))
            })?;
            if payload.records.len() > 10_000 {
                return Err(HandlerError::invalid(
                    "records must not exceed 10,000 entries",
                ));
            }
            let records = match payload.operation {
                TransformOperation::SelectFields { fields } => {
                    if fields.is_empty() || fields.len() > 100 {
                        return Err(HandlerError::invalid("fields must contain 1 to 100 names"));
                    }
                    payload
                        .records
                        .into_iter()
                        .map(|record| {
                            fields
                                .iter()
                                .filter_map(|field| {
                                    record
                                        .get(field)
                                        .cloned()
                                        .map(|value| (field.clone(), value))
                                })
                                .collect::<Map<_, _>>()
                        })
                        .collect::<Vec<_>>()
                }
                TransformOperation::RenameField { from, to } => {
                    if from.is_empty() || to.is_empty() {
                        return Err(HandlerError::invalid("rename fields must not be empty"));
                    }
                    payload
                        .records
                        .into_iter()
                        .map(|mut record| {
                            if let Some(value) = record.remove(&from) {
                                record.insert(to.clone(), value);
                            }
                            record
                        })
                        .collect::<Vec<_>>()
                }
            };
            let count = records.len();
            Ok(json!({ "records": records, "count": count }))
        })
    }
}

struct FailOnce;

impl JobHandler for FailOnce {
    fn execute(&self, context: HandlerContext, payload: Value) -> HandlerFuture {
        Box::pin(async move {
            if context.attempt_number == 1 {
                Err(HandlerError {
                    code: "DEVELOPMENT_FAILURE",
                    message: "intentional first-attempt failure".to_owned(),
                    retryable: true,
                    retry_after: None,
                })
            } else {
                Ok(json!({ "recovered": true, "input": payload }))
            }
        })
    }
}

struct Sleep;

#[derive(Deserialize)]
struct SleepPayload {
    milliseconds: u64,
}

impl JobHandler for Sleep {
    fn execute(&self, _context: HandlerContext, payload: Value) -> HandlerFuture {
        Box::pin(async move {
            let payload: SleepPayload = serde_json::from_value(payload).map_err(|error| {
                HandlerError::invalid(format!("invalid sleep payload: {error}"))
            })?;
            if !(1..=120_000).contains(&payload.milliseconds) {
                return Err(HandlerError::invalid(
                    "milliseconds must be between 1 and 120000",
                ));
            }
            tokio::time::sleep(std::time::Duration::from_millis(payload.milliseconds)).await;
            Ok(json!({ "slept_milliseconds": payload.milliseconds }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{HandlerContext, HandlerRegistry};
    use serde_json::json;

    #[tokio::test]
    async fn report_handler_generates_aggregates() {
        let handler = HandlerRegistry::new("test", None)
            .get("report.generate")
            .expect("handler exists");
        let result = handler
            .execute(
                HandlerContext {
                    attempt_number: 1,
                    max_attempts: 3,
                },
                json!({"values": [1, 2, 3]}),
            )
            .await
            .expect("report should succeed");
        assert_eq!(result["sum"], 6.0);
        assert_eq!(result["average"], 2.0);
    }

    #[tokio::test]
    async fn fail_once_is_retryable_then_succeeds() {
        let handler = HandlerRegistry::new("test", None)
            .get("test.fail_once")
            .expect("handler exists");
        let first = handler
            .execute(
                HandlerContext {
                    attempt_number: 1,
                    max_attempts: 3,
                },
                json!({}),
            )
            .await;
        assert!(first.expect_err("first attempt fails").retryable);
        let second = handler
            .execute(
                HandlerContext {
                    attempt_number: 2,
                    max_attempts: 3,
                },
                json!({}),
            )
            .await;
        assert!(second.is_ok());
    }

    #[test]
    fn development_handler_is_not_registered_in_production() {
        assert!(
            HandlerRegistry::new("production", None)
                .get("test.fail_once")
                .is_none()
        );
        assert!(
            HandlerRegistry::new("production", None)
                .get("test.sleep")
                .is_none()
        );
    }
}
