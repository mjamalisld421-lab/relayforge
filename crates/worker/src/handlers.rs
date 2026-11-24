use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc};

use serde::Deserialize;
use serde_json::{Map, Value, json};

pub type HandlerFuture = Pin<Box<dyn Future<Output = Result<Value, HandlerError>> + Send>>;

#[derive(Debug, Clone, Copy)]
pub struct HandlerContext {
    pub attempt_number: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandlerError {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

impl HandlerError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: "INVALID_PAYLOAD",
            message: message.into(),
            retryable: false,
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
    pub fn new(app_env: &str) -> Self {
        let mut handlers: HashMap<&'static str, Arc<dyn JobHandler>> = HashMap::new();
        handlers.insert("report.generate", Arc::new(ReportGenerate));
        handlers.insert("data.transform", Arc::new(DataTransform));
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
        let handler = HandlerRegistry::new("test")
            .get("report.generate")
            .expect("handler exists");
        let result = handler
            .execute(
                HandlerContext { attempt_number: 1 },
                json!({"values": [1, 2, 3]}),
            )
            .await
            .expect("report should succeed");
        assert_eq!(result["sum"], 6.0);
        assert_eq!(result["average"], 2.0);
    }

    #[tokio::test]
    async fn fail_once_is_retryable_then_succeeds() {
        let handler = HandlerRegistry::new("test")
            .get("test.fail_once")
            .expect("handler exists");
        let first = handler
            .execute(HandlerContext { attempt_number: 1 }, json!({}))
            .await;
        assert!(first.expect_err("first attempt fails").retryable);
        let second = handler
            .execute(HandlerContext { attempt_number: 2 }, json!({}))
            .await;
        assert!(second.is_ok());
    }

    #[test]
    fn development_handler_is_not_registered_in_production() {
        assert!(
            HandlerRegistry::new("production")
                .get("test.fail_once")
                .is_none()
        );
        assert!(
            HandlerRegistry::new("production")
                .get("test.sleep")
                .is_none()
        );
    }
}
