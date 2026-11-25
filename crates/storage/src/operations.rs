use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::StorageError;

#[derive(Debug, Serialize, FromRow)]
pub struct OverviewMetrics {
    pub total_jobs: i64,
    pub queued_jobs: i64,
    pub running_jobs: i64,
    pub succeeded_jobs: i64,
    pub dead_letter_jobs: i64,
    pub cancelled_jobs: i64,
    pub retry_scheduled_jobs: i64,
    pub retry_attempts: i64,
    pub webhook_delivered: i64,
    pub webhook_failed: i64,
    pub average_execution_ms: Option<f64>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct WorkerView {
    pub worker_id: String,
    pub queues: Vec<String>,
    pub concurrency: i32,
    pub active_jobs: i64,
    pub started_at: DateTime<Utc>,
    pub last_heartbeat_at: DateTime<Utc>,
    pub stopped_at: Option<DateTime<Utc>>,
    pub active: bool,
}

#[derive(Clone)]
pub struct OperationsRepository {
    pool: PgPool,
}
impl OperationsRepository {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    pub async fn overview(&self, workspace_id: Uuid) -> Result<OverviewMetrics, StorageError> {
        Ok(sqlx::query_as::<_,OverviewMetrics>(r#"
            SELECT count(*) AS total_jobs,
              count(*) FILTER(WHERE status='QUEUED') AS queued_jobs,
              count(*) FILTER(WHERE status='RUNNING') AS running_jobs,
              count(*) FILTER(WHERE status='SUCCEEDED') AS succeeded_jobs,
              count(*) FILTER(WHERE status='DEAD_LETTER') AS dead_letter_jobs,
              count(*) FILTER(WHERE status='CANCELLED') AS cancelled_jobs,
              count(*) FILTER(WHERE status='RETRY_SCHEDULED') AS retry_scheduled_jobs,
              (SELECT count(*) FROM job_attempts a JOIN jobs aj ON aj.id=a.job_id WHERE aj.workspace_id=$1 AND a.attempt_number>1) AS retry_attempts,
              (SELECT count(*) FROM webhook_deliveries d WHERE d.workspace_id=$1 AND d.status='DELIVERED') AS webhook_delivered,
              (SELECT count(*) FROM webhook_deliveries d WHERE d.workspace_id=$1 AND d.status='DEAD_LETTER') AS webhook_failed,
              (SELECT avg(extract(epoch FROM (a.finished_at-a.started_at))*1000)::float8 FROM job_attempts a JOIN jobs aj ON aj.id=a.job_id WHERE aj.workspace_id=$1 AND a.finished_at IS NOT NULL) AS average_execution_ms
            FROM jobs WHERE workspace_id=$1
        "#).bind(workspace_id).fetch_one(&self.pool).await?)
    }
    pub async fn workers(&self) -> Result<Vec<WorkerView>, StorageError> {
        Ok(sqlx::query_as::<_,WorkerView>(r#"
            SELECT w.worker_id,w.queues,w.concurrency,w.started_at,w.last_heartbeat_at,w.stopped_at,
              count(j.id) AS active_jobs,
              (w.stopped_at IS NULL AND w.last_heartbeat_at>CURRENT_TIMESTAMP-interval '15 seconds') AS active
            FROM worker_instances w LEFT JOIN jobs j ON j.lease_owner=w.worker_id AND j.status='RUNNING'
            GROUP BY w.worker_id ORDER BY w.last_heartbeat_at DESC
        "#).fetch_all(&self.pool).await?)
    }
}
