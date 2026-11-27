use std::str::FromStr;

use chrono::{DateTime, Utc};
use relayforge_shared::models::{Job, JobAttempt, JobAttemptStatus, JobStatus};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder};
use thiserror::Error;
use uuid::Uuid;

pub(crate) const JOB_COLUMNS: &str = r#"
    id, workspace_id, job_type, queue_name, payload, priority, scheduled_at,
    status::text AS status, attempt_count, max_attempts,
    lease_owner, lease_expires_at, fencing_token, result,
    cancel_requested_at, error_code, error_message, created_at, updated_at
"#;

#[derive(Debug, Clone)]
pub struct NewJob {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub job_type: String,
    pub queue_name: String,
    pub payload: Value,
    pub priority: i16,
    pub scheduled_at: Option<DateTime<Utc>>,
    pub max_attempts: i32,
    pub idempotency_key: Option<String>,
    pub request_fingerprint: Option<Vec<u8>>,
}

impl NewJob {
    #[must_use]
    pub fn fingerprint(
        job_type: &str,
        queue_name: &str,
        payload: &Value,
        priority: i16,
        scheduled_at: Option<DateTime<Utc>>,
        max_attempts: i32,
    ) -> Vec<u8> {
        let canonical = serde_json::json!({
            "job_type": job_type,
            "queue_name": queue_name,
            "payload": payload,
            "priority": priority,
            "scheduled_at": scheduled_at,
            "max_attempts": max_attempts,
        });
        Sha256::digest(serde_json::to_vec(&canonical).expect("JSON values are serializable"))
            .to_vec()
    }
}

#[derive(Debug, Clone)]
pub struct JobListFilter {
    pub workspace_id: Uuid,
    pub status: Option<JobStatus>,
    pub queue_name: Option<String>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CreateJobOutcome {
    Created(Job),
    Existing(Job),
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database operation failed")]
    Database(#[from] sqlx::Error),
    #[error("database returned an invalid job status: {0}")]
    InvalidStatus(String),
    #[error("idempotency key was already used for a different request")]
    IdempotencyConflict,
    #[error("event identifier was already used for different event data")]
    EventConflict,
    #[error("database returned an invalid webhook delivery status: {0}")]
    InvalidDeliveryStatus(String),
    #[error("database returned an invalid workspace role: {0}")]
    InvalidRole(String),
    #[error("workspace quota exceeded: {0}")]
    QuotaExceeded(&'static str),
    #[error("resource conflict: {0}")]
    Conflict(&'static str),
}

#[derive(Clone)]
pub struct JobRepository {
    pool: PgPool,
}

impl JobRepository {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn ping(&self) -> Result<(), StorageError> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    pub async fn create(&self, new_job: NewJob) -> Result<CreateJobOutcome, StorageError> {
        let mut transaction = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(726394101)")
            .execute(&mut *transaction)
            .await?;
        let global_active: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM jobs WHERE status IN ('QUEUED','RUNNING','RETRY_SCHEDULED')",
        )
        .fetch_one(&mut *transaction)
        .await?;
        if global_active >= 100 {
            return Err(StorageError::QuotaExceeded("global active job capacity"));
        }
        let limits = sqlx::query_as::<_, WorkspaceJobLimits>(
            "SELECT job_limit_per_day,max_active_jobs FROM workspaces WHERE id=$1 AND archived_at IS NULL FOR UPDATE",
        )
        .bind(new_job.workspace_id)
        .fetch_one(&mut *transaction)
        .await?;
        let daily_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM jobs WHERE workspace_id=$1 AND created_at>=date_trunc('day',CURRENT_TIMESTAMP)",
        )
        .bind(new_job.workspace_id)
        .fetch_one(&mut *transaction)
        .await?;
        let active_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM jobs WHERE workspace_id=$1 AND status IN ('QUEUED','RUNNING','RETRY_SCHEDULED')",
        )
        .bind(new_job.workspace_id)
        .fetch_one(&mut *transaction)
        .await?;
        if daily_count >= i64::from(limits.job_limit_per_day) {
            return Err(StorageError::QuotaExceeded("daily job limit"));
        }
        if active_count >= i64::from(limits.max_active_jobs) {
            return Err(StorageError::QuotaExceeded("active job capacity"));
        }
        let query = format!(
            r#"
            INSERT INTO jobs (
                id, workspace_id, job_type, queue_name, payload, priority, scheduled_at,
                max_attempts, idempotency_key, request_fingerprint
            )
            VALUES ($1, $2, $3, $4, $5, $6, COALESCE($7, CURRENT_TIMESTAMP), $8, $9, $10)
            ON CONFLICT (workspace_id, idempotency_key) WHERE idempotency_key IS NOT NULL DO NOTHING
            RETURNING {JOB_COLUMNS}
            "#
        );

        let inserted = sqlx::query_as::<_, JobRow>(&query)
            .bind(new_job.id)
            .bind(new_job.workspace_id)
            .bind(&new_job.job_type)
            .bind(&new_job.queue_name)
            .bind(&new_job.payload)
            .bind(new_job.priority)
            .bind(new_job.scheduled_at)
            .bind(new_job.max_attempts)
            .bind(&new_job.idempotency_key)
            .bind(&new_job.request_fingerprint)
            .fetch_optional(&mut *transaction)
            .await?;

        if let Some(row) = inserted {
            transaction.commit().await?;
            return Ok(CreateJobOutcome::Created(row.try_into()?));
        }

        let key = new_job
            .idempotency_key
            .as_deref()
            .ok_or(StorageError::IdempotencyConflict)?;
        let existing_query = format!(
            "SELECT {JOB_COLUMNS}, request_fingerprint FROM jobs WHERE workspace_id = $1 AND idempotency_key = $2 FOR UPDATE"
        );
        let row = sqlx::query_as::<_, ExistingJobRow>(&existing_query)
            .bind(new_job.workspace_id)
            .bind(key)
            .fetch_one(&mut *transaction)
            .await?;

        if Some(row.request_fingerprint.as_slice()) != new_job.request_fingerprint.as_deref() {
            return Err(StorageError::IdempotencyConflict);
        }

        transaction.commit().await?;
        Ok(CreateJobOutcome::Existing(row.job.try_into()?))
    }

    pub async fn get(&self, workspace_id: Uuid, id: Uuid) -> Result<Option<Job>, StorageError> {
        let query = format!("SELECT {JOB_COLUMNS} FROM jobs WHERE workspace_id = $1 AND id = $2");
        sqlx::query_as::<_, JobRow>(&query)
            .bind(workspace_id)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .map(TryInto::try_into)
            .transpose()
    }

    pub async fn list(&self, filter: &JobListFilter) -> Result<Vec<Job>, StorageError> {
        let mut query = QueryBuilder::<Postgres>::new(format!("SELECT {JOB_COLUMNS} FROM jobs"));
        let separated = query
            .push(" WHERE workspace_id = ")
            .push_bind(filter.workspace_id);

        if let Some(status) = filter.status {
            separated
                .push(" AND status = ")
                .push_bind(status.as_str())
                .push("::job_status");
        }
        if let Some(queue_name) = &filter.queue_name {
            separated.push(" AND queue_name = ").push_bind(queue_name);
        }
        query
            .push(" ORDER BY created_at DESC, id DESC LIMIT ")
            .push_bind(filter.limit)
            .push(" OFFSET ")
            .push_bind(filter.offset);

        query
            .build_query_as::<JobRow>()
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(TryInto::try_into)
            .collect()
    }

    pub async fn attempts(
        &self,
        workspace_id: Uuid,
        job_id: Uuid,
    ) -> Result<Vec<JobAttempt>, StorageError> {
        sqlx::query_as::<_, AttemptRow>(
            r#"
            SELECT id, job_id, attempt_number, worker_id, fencing_token,
                   status::text AS status, started_at, finished_at, result,
                   error_code, error_message
            FROM job_attempts
            WHERE job_id = $1 AND EXISTS (SELECT 1 FROM jobs j WHERE j.id=job_attempts.job_id AND j.workspace_id=$2)
            ORDER BY attempt_number ASC
            "#,
        )
        .bind(job_id)
        .bind(workspace_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(TryInto::try_into)
        .collect()
    }

    pub async fn request_cancel(
        &self,
        workspace_id: Uuid,
        id: Uuid,
    ) -> Result<Option<Job>, StorageError> {
        let query = format!(
            r#"
            UPDATE jobs SET
                status = CASE
                    WHEN status IN ('QUEUED', 'RETRY_SCHEDULED') THEN 'CANCELLED'::job_status
                    ELSE status
                END,
                cancel_requested_at = CURRENT_TIMESTAMP,
                error_code = CASE
                    WHEN status IN ('QUEUED', 'RETRY_SCHEDULED') THEN 'CANCELLED'
                    ELSE error_code
                END,
                error_message = CASE
                    WHEN status IN ('QUEUED', 'RETRY_SCHEDULED') THEN 'job cancelled before execution'
                    ELSE error_message
                END
            WHERE workspace_id = $1 AND id = $2 AND status IN ('QUEUED', 'RETRY_SCHEDULED', 'RUNNING')
            RETURNING {JOB_COLUMNS}
            "#
        );
        sqlx::query_as::<_, JobRow>(&query)
            .bind(workspace_id)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .map(TryInto::try_into)
            .transpose()
    }

    pub async fn retry_dead_letter(
        &self,
        workspace_id: Uuid,
        id: Uuid,
    ) -> Result<Option<Job>, StorageError> {
        let query = format!(
            r#"
            UPDATE jobs SET
                status = 'QUEUED',
                scheduled_at = CURRENT_TIMESTAMP,
                max_attempts = max_attempts + 1,
                cancel_requested_at = NULL,
                error_code = NULL,
                error_message = NULL
            WHERE workspace_id = $1 AND id = $2 AND status = 'DEAD_LETTER' AND max_attempts < 100
            RETURNING {JOB_COLUMNS}
            "#
        );
        sqlx::query_as::<_, JobRow>(&query)
            .bind(workspace_id)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .map(TryInto::try_into)
            .transpose()
    }
}

#[derive(Debug, FromRow)]
struct WorkspaceJobLimits {
    job_limit_per_day: i32,
    max_active_jobs: i32,
}

#[derive(Debug, FromRow)]
pub(crate) struct JobRow {
    id: Uuid,
    workspace_id: Uuid,
    job_type: String,
    queue_name: String,
    payload: Value,
    priority: i16,
    scheduled_at: DateTime<Utc>,
    status: String,
    attempt_count: i32,
    max_attempts: i32,
    lease_owner: Option<String>,
    lease_expires_at: Option<DateTime<Utc>>,
    cancel_requested_at: Option<DateTime<Utc>>,
    fencing_token: i64,
    result: Option<Value>,
    error_code: Option<String>,
    error_message: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct ExistingJobRow {
    #[sqlx(flatten)]
    job: JobRow,
    request_fingerprint: Vec<u8>,
}

impl TryFrom<JobRow> for Job {
    type Error = StorageError;

    fn try_from(row: JobRow) -> Result<Self, Self::Error> {
        let status = JobStatus::from_str(&row.status)
            .map_err(|_| StorageError::InvalidStatus(row.status.clone()))?;
        Ok(Self {
            id: row.id,
            workspace_id: row.workspace_id,
            job_type: row.job_type,
            queue_name: row.queue_name,
            payload: row.payload,
            priority: row.priority,
            scheduled_at: row.scheduled_at,
            status,
            attempt_count: row.attempt_count,
            max_attempts: row.max_attempts,
            lease_owner: row.lease_owner,
            lease_expires_at: row.lease_expires_at,
            cancel_requested_at: row.cancel_requested_at,
            fencing_token: row.fencing_token,
            result: row.result,
            error_code: row.error_code,
            error_message: row.error_message,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[derive(Debug, FromRow)]
struct AttemptRow {
    id: Uuid,
    job_id: Uuid,
    attempt_number: i32,
    worker_id: String,
    fencing_token: i64,
    status: String,
    started_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
    result: Option<Value>,
    error_code: Option<String>,
    error_message: Option<String>,
}

impl TryFrom<AttemptRow> for JobAttempt {
    type Error = StorageError;

    fn try_from(row: AttemptRow) -> Result<Self, Self::Error> {
        let status = JobAttemptStatus::from_str(&row.status)
            .map_err(|_| StorageError::InvalidStatus(row.status.clone()))?;
        Ok(Self {
            id: row.id,
            job_id: row.job_id,
            attempt_number: row.attempt_number,
            worker_id: row.worker_id,
            fencing_token: row.fencing_token,
            status,
            started_at: row.started_at,
            finished_at: row.finished_at,
            result: row.result,
            error_code: row.error_code,
            error_message: row.error_message,
        })
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use serde_json::json;

    use super::NewJob;

    #[test]
    fn equivalent_requests_have_identical_fingerprints() {
        let at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        let first = NewJob::fingerprint(
            "report.generate",
            "default",
            &json!({"b": 2, "a": 1}),
            5,
            Some(at),
            3,
        );
        let second = NewJob::fingerprint(
            "report.generate",
            "default",
            &json!({"a": 1, "b": 2}),
            5,
            Some(at),
            3,
        );

        assert_eq!(first, second);
    }

    #[test]
    fn changed_requests_have_different_fingerprints() {
        let first = NewJob::fingerprint("report.generate", "default", &json!({"a": 1}), 0, None, 3);
        let second =
            NewJob::fingerprint("report.generate", "default", &json!({"a": 2}), 0, None, 3);

        assert_ne!(first, second);
    }
}
