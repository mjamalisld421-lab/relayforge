use std::str::FromStr;

use chrono::{DateTime, Utc};
use relayforge_shared::models::{Job, JobStatus};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::jobs::{JobRow, StorageError};

const CLAIMED_JOB_COLUMNS: &str = r#"
    job.id AS id, job.workspace_id AS workspace_id, job.job_type AS job_type, job.queue_name AS queue_name,
    job.payload AS payload, job.priority AS priority, job.scheduled_at AS scheduled_at,
    job.status::text AS status, job.attempt_count AS attempt_count,
    job.max_attempts AS max_attempts, job.lease_owner AS lease_owner,
    job.lease_expires_at AS lease_expires_at, job.fencing_token AS fencing_token,
    job.result AS result, job.cancel_requested_at AS cancel_requested_at,
    job.error_code AS error_code, job.error_message AS error_message,
    job.created_at AS created_at, job.updated_at AS updated_at
"#;

#[derive(Debug, Clone, PartialEq)]
pub struct ClaimedJob {
    pub job: Job,
    pub attempt_id: Uuid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseOutcome {
    Renewed,
    CancelRequested,
    Stale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptFailureStatus {
    Failed,
    TimedOut,
}

impl AttemptFailureStatus {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "FAILED",
            Self::TimedOut => "TIMED_OUT",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureDisposition {
    RetryScheduled(DateTime<Utc>),
    DeadLetter,
    Stale,
}

#[derive(Debug, Clone, Copy)]
pub struct JobFailure<'a> {
    pub code: &'a str,
    pub message: &'a str,
    pub retryable: bool,
    pub retry_delay_seconds: i32,
    pub attempt_status: AttemptFailureStatus,
}

#[derive(Clone)]
pub struct WorkerRepository {
    pool: PgPool,
}

impl WorkerRepository {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn heartbeat(
        &self,
        worker_id: &str,
        queues: &[String],
        concurrency: i32,
    ) -> Result<(), StorageError> {
        sqlx::query(
            r#"
            INSERT INTO worker_instances (worker_id, queues, concurrency)
            VALUES ($1, $2, $3)
            ON CONFLICT (worker_id) DO UPDATE SET
                queues = EXCLUDED.queues,
                concurrency = EXCLUDED.concurrency,
                last_heartbeat_at = CURRENT_TIMESTAMP,
                stopped_at = NULL
            "#,
        )
        .bind(worker_id)
        .bind(queues)
        .bind(concurrency)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn mark_stopped(&self, worker_id: &str) -> Result<(), StorageError> {
        sqlx::query(
            "UPDATE worker_instances SET stopped_at = CURRENT_TIMESTAMP WHERE worker_id = $1",
        )
        .bind(worker_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn claim_next(
        &self,
        worker_id: &str,
        queues: &[String],
        lease_seconds: i32,
    ) -> Result<Option<ClaimedJob>, StorageError> {
        let mut transaction = self.pool.begin().await?;
        let query = format!(
            r#"
            WITH candidate AS (
                SELECT id
                FROM jobs
                WHERE status IN ('QUEUED', 'RETRY_SCHEDULED')
                  AND scheduled_at <= CURRENT_TIMESTAMP
                  AND attempt_count < max_attempts
                  AND queue_name = ANY($1)
                ORDER BY priority DESC, scheduled_at ASC, created_at ASC, id ASC
                FOR UPDATE SKIP LOCKED
                LIMIT 1
            )
            UPDATE jobs AS job SET
                status = 'RUNNING',
                attempt_count = job.attempt_count + 1,
                lease_owner = $2,
                lease_expires_at = CURRENT_TIMESTAMP + make_interval(secs => $3),
                fencing_token = job.fencing_token + 1,
                cancel_requested_at = NULL,
                error_code = NULL,
                error_message = NULL
            FROM candidate
            WHERE job.id = candidate.id
            RETURNING {CLAIMED_JOB_COLUMNS}
            "#
        );
        let row = sqlx::query_as::<_, JobRow>(&query)
            .bind(queues)
            .bind(worker_id)
            .bind(f64::from(lease_seconds))
            .fetch_optional(&mut *transaction)
            .await?;
        let Some(row) = row else {
            transaction.commit().await?;
            return Ok(None);
        };
        let job: Job = row.try_into()?;
        let attempt_id = Uuid::now_v7();
        sqlx::query(
            r#"
            INSERT INTO job_attempts (
                id, job_id, attempt_number, worker_id, fencing_token
            ) VALUES ($1, $2, $3, $4, $5)
            "#,
        )
        .bind(attempt_id)
        .bind(job.id)
        .bind(job.attempt_count)
        .bind(worker_id)
        .bind(job.fencing_token)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(Some(ClaimedJob { job, attempt_id }))
    }

    pub async fn renew_lease(
        &self,
        job_id: Uuid,
        worker_id: &str,
        fencing_token: i64,
        lease_seconds: i32,
    ) -> Result<LeaseOutcome, StorageError> {
        let cancel_requested_at = sqlx::query_scalar::<_, Option<DateTime<Utc>>>(
            r#"
            UPDATE jobs SET
                lease_expires_at = CURRENT_TIMESTAMP + make_interval(secs => $4)
            WHERE id = $1
              AND status = 'RUNNING'
              AND lease_owner = $2
              AND fencing_token = $3
              AND lease_expires_at > CURRENT_TIMESTAMP
            RETURNING cancel_requested_at
            "#,
        )
        .bind(job_id)
        .bind(worker_id)
        .bind(fencing_token)
        .bind(f64::from(lease_seconds))
        .fetch_optional(&self.pool)
        .await?;

        match cancel_requested_at {
            None => Ok(LeaseOutcome::Stale),
            Some(Some(_)) => Ok(LeaseOutcome::CancelRequested),
            Some(None) => Ok(LeaseOutcome::Renewed),
        }
    }

    pub async fn complete(
        &self,
        claimed: &ClaimedJob,
        result: &Value,
    ) -> Result<bool, StorageError> {
        let mut transaction = self.pool.begin().await?;
        let updated = sqlx::query(
            r#"
            UPDATE jobs SET
                status = 'SUCCEEDED', result = $4,
                lease_owner = NULL, lease_expires_at = NULL,
                cancel_requested_at = NULL,
                error_code = NULL, error_message = NULL
            WHERE id = $1 AND status = 'RUNNING'
              AND lease_owner = $2 AND fencing_token = $3
            "#,
        )
        .bind(claimed.job.id)
        .bind(&claimed.job.lease_owner)
        .bind(claimed.job.fencing_token)
        .bind(result)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if updated == 0 {
            transaction.rollback().await?;
            return Ok(false);
        }
        sqlx::query(
            r#"
            UPDATE job_attempts SET
                status = 'SUCCEEDED', finished_at = CURRENT_TIMESTAMP, result = $2
            WHERE id = $1 AND status = 'RUNNING'
            "#,
        )
        .bind(claimed.attempt_id)
        .bind(result)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    pub async fn fail(
        &self,
        claimed: &ClaimedJob,
        failure: JobFailure<'_>,
    ) -> Result<FailureDisposition, StorageError> {
        let mut transaction = self.pool.begin().await?;
        let owned = sqlx::query_as::<_, OwnedJobRow>(
            r#"
            SELECT attempt_count, max_attempts
            FROM jobs
            WHERE id = $1 AND status = 'RUNNING'
              AND lease_owner = $2 AND fencing_token = $3
            FOR UPDATE
            "#,
        )
        .bind(claimed.job.id)
        .bind(&claimed.job.lease_owner)
        .bind(claimed.job.fencing_token)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(owned) = owned else {
            transaction.rollback().await?;
            return Ok(FailureDisposition::Stale);
        };

        let should_retry = failure.retryable && owned.attempt_count < owned.max_attempts;
        let row = sqlx::query_as::<_, FailureRow>(
            r#"
            UPDATE jobs SET
                status = CASE WHEN $4 THEN 'RETRY_SCHEDULED'::job_status ELSE 'DEAD_LETTER'::job_status END,
                scheduled_at = CASE
                    WHEN $4 THEN CURRENT_TIMESTAMP + make_interval(secs => $5)
                    ELSE scheduled_at
                END,
                lease_owner = NULL, lease_expires_at = NULL,
                cancel_requested_at = NULL,
                error_code = $6, error_message = $7
            WHERE id = $1 AND status = 'RUNNING'
              AND lease_owner = $2 AND fencing_token = $3
            RETURNING status::text AS status, scheduled_at
            "#,
        )
        .bind(claimed.job.id)
        .bind(&claimed.job.lease_owner)
        .bind(claimed.job.fencing_token)
        .bind(should_retry)
        .bind(f64::from(failure.retry_delay_seconds))
        .bind(failure.code)
        .bind(failure.message)
        .fetch_one(&mut *transaction)
        .await?;
        sqlx::query(
            r#"
            UPDATE job_attempts SET
                status = $2::job_attempt_status,
                finished_at = CURRENT_TIMESTAMP,
                error_code = $3, error_message = $4
            WHERE id = $1 AND status = 'RUNNING'
            "#,
        )
        .bind(claimed.attempt_id)
        .bind(failure.attempt_status.as_str())
        .bind(failure.code)
        .bind(failure.message)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;

        match JobStatus::from_str(&row.status)
            .map_err(|_| StorageError::InvalidStatus(row.status.clone()))?
        {
            JobStatus::RetryScheduled => Ok(FailureDisposition::RetryScheduled(row.scheduled_at)),
            JobStatus::DeadLetter => Ok(FailureDisposition::DeadLetter),
            other => Err(StorageError::InvalidStatus(other.to_string())),
        }
    }

    pub async fn cancel_owned(&self, claimed: &ClaimedJob) -> Result<bool, StorageError> {
        let mut transaction = self.pool.begin().await?;
        let updated = sqlx::query(
            r#"
            UPDATE jobs SET
                status = 'CANCELLED', lease_owner = NULL, lease_expires_at = NULL,
                cancel_requested_at = CURRENT_TIMESTAMP,
                error_code = 'CANCELLED', error_message = 'job cancellation was requested'
            WHERE id = $1 AND status = 'RUNNING'
              AND lease_owner = $2 AND fencing_token = $3
            "#,
        )
        .bind(claimed.job.id)
        .bind(&claimed.job.lease_owner)
        .bind(claimed.job.fencing_token)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if updated == 0 {
            transaction.rollback().await?;
            return Ok(false);
        }
        sqlx::query(
            r#"
            UPDATE job_attempts SET
                status = 'CANCELLED', finished_at = CURRENT_TIMESTAMP,
                error_code = 'CANCELLED', error_message = 'job cancellation was requested'
            WHERE id = $1 AND status = 'RUNNING'
            "#,
        )
        .bind(claimed.attempt_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    pub async fn recover_expired(&self, limit: i64) -> Result<u64, StorageError> {
        let mut transaction = self.pool.begin().await?;
        let expired = sqlx::query_as::<_, ExpiredJobRow>(
            r#"
            SELECT id, fencing_token, attempt_count, max_attempts
            FROM jobs
            WHERE status = 'RUNNING' AND lease_expires_at <= CURRENT_TIMESTAMP
            ORDER BY lease_expires_at ASC
            FOR UPDATE SKIP LOCKED
            LIMIT $1
            "#,
        )
        .bind(limit)
        .fetch_all(&mut *transaction)
        .await?;

        for job in &expired {
            let retry = job.attempt_count < job.max_attempts;
            sqlx::query(
                r#"
                UPDATE jobs SET
                    status = CASE WHEN $3 THEN 'RETRY_SCHEDULED'::job_status ELSE 'DEAD_LETTER'::job_status END,
                    scheduled_at = CASE WHEN $3 THEN CURRENT_TIMESTAMP ELSE scheduled_at END,
                    lease_owner = NULL, lease_expires_at = NULL,
                    cancel_requested_at = NULL,
                    error_code = 'LEASE_EXPIRED',
                    error_message = 'worker lease expired before completion'
                WHERE id = $1 AND fencing_token = $2 AND status = 'RUNNING'
                "#,
            )
            .bind(job.id)
            .bind(job.fencing_token)
            .bind(retry)
            .execute(&mut *transaction)
            .await?;
            sqlx::query(
                r#"
                UPDATE job_attempts SET
                    status = 'LEASE_EXPIRED', finished_at = CURRENT_TIMESTAMP,
                    error_code = 'LEASE_EXPIRED',
                    error_message = 'worker lease expired before completion'
                WHERE job_id = $1 AND fencing_token = $2 AND status = 'RUNNING'
                "#,
            )
            .bind(job.id)
            .bind(job.fencing_token)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(expired.len() as u64)
    }
}

#[derive(Debug, FromRow)]
struct OwnedJobRow {
    attempt_count: i32,
    max_attempts: i32,
}

#[derive(Debug, FromRow)]
struct FailureRow {
    status: String,
    scheduled_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct ExpiredJobRow {
    id: Uuid,
    fencing_token: i64,
    attempt_count: i32,
    max_attempts: i32,
}
