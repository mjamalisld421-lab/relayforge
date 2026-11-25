use chrono::{DateTime, Utc};
use relayforge_shared::models::{
    WebhookDelivery, WebhookDeliveryAttempt, WebhookDeliveryStatus, WebhookEndpoint, WebhookEvent,
};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::StorageError;

#[derive(Debug, Clone)]
pub struct CreateEndpoint {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub event_types: Vec<String>,
    pub encrypted_secret: Vec<u8>,
    pub secret_nonce: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PublishEvent {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub event_id: String,
    pub event_type: String,
    pub data: Value,
    pub payload_bytes: Vec<u8>,
    pub max_attempts: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublishEventOutcome {
    pub event: WebhookEvent,
    pub deliveries: Vec<WebhookDelivery>,
    pub existing: bool,
}

#[derive(Debug, Clone)]
pub struct DeliveryContext {
    pub delivery: WebhookDelivery,
    pub external_event_id: String,
    pub event_type: String,
    pub payload_bytes: Vec<u8>,
    pub endpoint_url: String,
    pub encrypted_secret: Vec<u8>,
    pub secret_nonce: Vec<u8>,
}

pub struct RecordDeliveryAttempt<'a> {
    pub delivery_id: Uuid,
    pub attempt_number: i32,
    pub max_attempts: i32,
    pub status_code: Option<u16>,
    pub succeeded: bool,
    pub retryable: bool,
    pub response_body: Option<&'a str>,
    pub error_message: Option<&'a str>,
}

#[derive(Clone)]
pub struct WebhookRepository {
    pool: PgPool,
}

impl WebhookRepository {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn create_endpoint(
        &self,
        input: CreateEndpoint,
    ) -> Result<WebhookEndpoint, StorageError> {
        sqlx::query_as::<_, EndpointRow>(
            r#"
            INSERT INTO webhook_endpoints (
                id, workspace_id, name, url, enabled, event_types, encrypted_secret, secret_nonce
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING id, name, url, enabled, event_types, secret_version,
                      created_at, updated_at, archived_at
            "#,
        )
        .bind(input.id)
        .bind(input.workspace_id)
        .bind(input.name)
        .bind(input.url)
        .bind(input.enabled)
        .bind(input.event_types)
        .bind(input.encrypted_secret)
        .bind(input.secret_nonce)
        .fetch_one(&self.pool)
        .await
        .map(Into::into)
        .map_err(Into::into)
    }

    pub async fn list_endpoints(
        &self,
        workspace_id: Uuid,
    ) -> Result<Vec<WebhookEndpoint>, StorageError> {
        Ok(sqlx::query_as::<_, EndpointRow>(
            r#"
            SELECT id, name, url, enabled, event_types, secret_version,
                   created_at, updated_at, archived_at
            FROM webhook_endpoints WHERE workspace_id=$1 AND archived_at IS NULL
            ORDER BY created_at DESC, id DESC
            "#,
        )
        .bind(workspace_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
    }

    pub async fn get_endpoint(
        &self,
        workspace_id: Uuid,
        id: Uuid,
    ) -> Result<Option<WebhookEndpoint>, StorageError> {
        Ok(sqlx::query_as::<_, EndpointRow>(
            r#"
            SELECT id, name, url, enabled, event_types, secret_version,
                   created_at, updated_at, archived_at
            FROM webhook_endpoints WHERE workspace_id=$1 AND id = $2 AND archived_at IS NULL
            "#,
        )
        .bind(workspace_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .map(Into::into))
    }

    pub async fn update_endpoint(
        &self,
        workspace_id: Uuid,
        id: Uuid,
        name: &str,
        url: &str,
        enabled: bool,
        event_types: &[String],
    ) -> Result<Option<WebhookEndpoint>, StorageError> {
        Ok(sqlx::query_as::<_, EndpointRow>(
            r#"
            UPDATE webhook_endpoints SET name = $3, url = $4, enabled = $5, event_types = $6
            WHERE workspace_id=$1 AND id = $2 AND archived_at IS NULL
            RETURNING id, name, url, enabled, event_types, secret_version,
                      created_at, updated_at, archived_at
            "#,
        )
        .bind(workspace_id)
        .bind(id)
        .bind(name)
        .bind(url)
        .bind(enabled)
        .bind(event_types)
        .fetch_optional(&self.pool)
        .await?
        .map(Into::into))
    }

    pub async fn archive_endpoint(
        &self,
        workspace_id: Uuid,
        id: Uuid,
    ) -> Result<bool, StorageError> {
        Ok(sqlx::query(
            "UPDATE webhook_endpoints SET enabled = FALSE, archived_at = CURRENT_TIMESTAMP WHERE workspace_id=$1 AND id = $2 AND archived_at IS NULL"
        ).bind(workspace_id).bind(id).execute(&self.pool).await?.rows_affected() == 1)
    }

    pub async fn rotate_secret(
        &self,
        workspace_id: Uuid,
        id: Uuid,
        encrypted_secret: &[u8],
        nonce: &[u8],
    ) -> Result<Option<WebhookEndpoint>, StorageError> {
        Ok(sqlx::query_as::<_, EndpointRow>(
            r#"
            UPDATE webhook_endpoints SET
                encrypted_secret = $3, secret_nonce = $4, secret_version = secret_version + 1
            WHERE workspace_id=$1 AND id = $2 AND archived_at IS NULL
            RETURNING id, name, url, enabled, event_types, secret_version,
                      created_at, updated_at, archived_at
            "#,
        )
        .bind(workspace_id)
        .bind(id)
        .bind(encrypted_secret)
        .bind(nonce)
        .fetch_optional(&self.pool)
        .await?
        .map(Into::into))
    }

    pub async fn publish(&self, input: PublishEvent) -> Result<PublishEventOutcome, StorageError> {
        let mut tx = self.pool.begin().await?;
        let webhook_limit: i32 = sqlx::query_scalar(
            "SELECT webhook_limit_per_day FROM workspaces WHERE id=$1 AND archived_at IS NULL FOR UPDATE",
        )
        .bind(input.workspace_id)
        .fetch_one(&mut *tx)
        .await?;
        let inserted = sqlx::query_as::<_, EventRow>(
            r#"
            INSERT INTO webhook_events (id, workspace_id, event_id, event_type, data, payload_bytes)
            VALUES ($1, $2, $3, $4, $5, $6)
            ON CONFLICT (workspace_id, event_id) DO NOTHING
            RETURNING id, event_id, event_type, data, created_at
            "#,
        )
        .bind(input.id)
        .bind(input.workspace_id)
        .bind(&input.event_id)
        .bind(&input.event_type)
        .bind(&input.data)
        .bind(&input.payload_bytes)
        .fetch_optional(&mut *tx)
        .await?;
        if inserted.is_none() {
            let existing = sqlx::query_as::<_, ExistingEventRow>(
                "SELECT id, event_id, event_type, data, created_at, payload_bytes FROM webhook_events WHERE workspace_id=$1 AND event_id = $2 FOR UPDATE"
            ).bind(input.workspace_id).bind(&input.event_id).fetch_one(&mut *tx).await?;
            if existing.event.event_type != input.event_type
                || existing.event.data != input.data
                || existing.payload_bytes != input.payload_bytes
            {
                return Err(StorageError::EventConflict);
            }
            let deliveries = fetch_event_deliveries(&mut tx, existing.event.id).await?;
            tx.commit().await?;
            return Ok(PublishEventOutcome {
                event: existing.event.into(),
                deliveries,
                existing: true,
            });
        }
        let event: WebhookEvent = inserted.expect("checked above").into();
        let endpoint_ids = sqlx::query_scalar::<_, Uuid>(
            r#"
            SELECT id FROM webhook_endpoints
            WHERE workspace_id=$1 AND enabled = TRUE AND archived_at IS NULL
              AND event_types @> ARRAY[$2]::text[]
            ORDER BY id
            "#,
        )
        .bind(input.workspace_id)
        .bind(&input.event_type)
        .fetch_all(&mut *tx)
        .await?;
        let delivery_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM webhook_deliveries WHERE workspace_id=$1 AND created_at>=date_trunc('day',CURRENT_TIMESTAMP)",
        )
        .bind(input.workspace_id)
        .fetch_one(&mut *tx)
        .await?;
        if delivery_count + endpoint_ids.len() as i64 > i64::from(webhook_limit) {
            return Err(StorageError::QuotaExceeded("daily webhook delivery limit"));
        }
        let mut deliveries = Vec::with_capacity(endpoint_ids.len());
        for endpoint_id in endpoint_ids {
            let job_id = Uuid::now_v7();
            let delivery_id = Uuid::now_v7();
            sqlx::query(
                r#"
                INSERT INTO jobs (id, workspace_id, job_type, queue_name, payload, max_attempts)
                VALUES ($1, $2, 'webhook.deliver', 'webhooks', $3, $4)
                "#,
            )
            .bind(job_id)
            .bind(input.workspace_id)
            .bind(serde_json::json!({"delivery_id": delivery_id}))
            .bind(input.max_attempts)
            .execute(&mut *tx)
            .await?;
            let delivery = sqlx::query_as::<_, DeliveryRow>(
                r#"
                INSERT INTO webhook_deliveries (id, workspace_id, event_id, endpoint_id, job_id)
                VALUES ($1, $2, $3, $4, $5)
                RETURNING id, event_id, endpoint_id, job_id, status::text AS status,
                          attempt_count, last_status_code, last_error, delivered_at,
                          created_at, updated_at
                "#,
            )
            .bind(delivery_id)
            .bind(input.workspace_id)
            .bind(event.id)
            .bind(endpoint_id)
            .bind(job_id)
            .fetch_one(&mut *tx)
            .await?;
            deliveries.push(delivery.try_into()?);
        }
        tx.commit().await?;
        Ok(PublishEventOutcome {
            event,
            deliveries,
            existing: false,
        })
    }

    pub async fn delivery_context(
        &self,
        id: Uuid,
    ) -> Result<Option<DeliveryContext>, StorageError> {
        let row = sqlx::query_as::<_, DeliveryContextRow>(
            r#"
            SELECT d.id, d.event_id, d.endpoint_id, d.job_id, d.status::text AS status,
                   d.attempt_count, d.last_status_code, d.last_error, d.delivered_at,
                   d.created_at, d.updated_at,
                   e.event_id AS external_event_id, e.event_type, e.payload_bytes,
                   ep.url AS endpoint_url, ep.encrypted_secret, ep.secret_nonce
            FROM webhook_deliveries d
            JOIN webhook_events e ON e.id = d.event_id
            JOIN webhook_endpoints ep ON ep.id = d.endpoint_id
            WHERE d.id = $1 AND ep.archived_at IS NULL
            "#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(TryInto::try_into).transpose()
    }

    pub async fn record_attempt(
        &self,
        input: RecordDeliveryAttempt<'_>,
    ) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            r#"
            INSERT INTO webhook_delivery_attempts (
                id, delivery_id, attempt_number, status_code, succeeded,
                retryable, response_body, error_message
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
        )
        .bind(Uuid::now_v7())
        .bind(input.delivery_id)
        .bind(input.attempt_number)
        .bind(input.status_code.map(i32::from))
        .bind(input.succeeded)
        .bind(input.retryable)
        .bind(input.response_body)
        .bind(input.error_message)
        .execute(&mut *tx)
        .await?;
        let status = if input.succeeded {
            "DELIVERED"
        } else if input.retryable && input.attempt_number < input.max_attempts {
            "RETRY_SCHEDULED"
        } else {
            "DEAD_LETTER"
        };
        sqlx::query(
            r#"
            UPDATE webhook_deliveries SET
                status = $2::webhook_delivery_status,
                attempt_count = $3,
                last_status_code = $4,
                last_error = $5,
                delivered_at = CASE WHEN $2 = 'DELIVERED' THEN CURRENT_TIMESTAMP ELSE NULL END
            WHERE id = $1
            "#,
        )
        .bind(input.delivery_id)
        .bind(status)
        .bind(input.attempt_number)
        .bind(input.status_code.map(i32::from))
        .bind(input.error_message)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn list_deliveries(
        &self,
        workspace_id: Uuid,
        limit: i64,
    ) -> Result<Vec<WebhookDelivery>, StorageError> {
        sqlx::query_as::<_, DeliveryRow>(
            r#"
            SELECT id, event_id, endpoint_id, job_id, status::text AS status,
                   attempt_count, last_status_code, last_error, delivered_at,
                   created_at, updated_at
            FROM webhook_deliveries WHERE workspace_id=$1 ORDER BY created_at DESC, id DESC LIMIT $2
            "#,
        )
        .bind(workspace_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(TryInto::try_into)
        .collect()
    }

    pub async fn get_delivery(
        &self,
        workspace_id: Uuid,
        id: Uuid,
    ) -> Result<Option<WebhookDelivery>, StorageError> {
        let row = sqlx::query_as::<_, DeliveryRow>(
            r#"
            SELECT id, event_id, endpoint_id, job_id, status::text AS status,
                   attempt_count, last_status_code, last_error, delivered_at,
                   created_at, updated_at
            FROM webhook_deliveries WHERE workspace_id=$1 AND id = $2
            "#,
        )
        .bind(workspace_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(TryInto::try_into).transpose()
    }

    pub async fn delivery_attempts(
        &self,
        workspace_id: Uuid,
        id: Uuid,
    ) -> Result<Vec<WebhookDeliveryAttempt>, StorageError> {
        Ok(sqlx::query_as::<_, DeliveryAttemptRow>(
            r#"
            SELECT id, delivery_id, attempt_number, status_code, succeeded,
                   retryable, response_body, error_message, created_at
            FROM webhook_delivery_attempts a WHERE delivery_id = $1 AND EXISTS (SELECT 1 FROM webhook_deliveries d WHERE d.id=a.delivery_id AND d.workspace_id=$2) ORDER BY attempt_number
            "#,
        )
        .bind(id)
        .bind(workspace_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(Into::into)
        .collect())
    }

    pub async fn replay_delivery(
        &self,
        workspace_id: Uuid,
        id: Uuid,
        max_attempts: i32,
    ) -> Result<Option<WebhookDelivery>, StorageError> {
        let mut tx = self.pool.begin().await?;
        let original = sqlx::query_as::<_, ReplayRow>(
            "SELECT event_id, endpoint_id FROM webhook_deliveries WHERE workspace_id=$1 AND id = $2 AND status = 'DEAD_LETTER' FOR UPDATE"
        ).bind(workspace_id).bind(id).fetch_optional(&mut *tx).await?;
        let Some(original) = original else {
            return Ok(None);
        };
        let job_id = Uuid::now_v7();
        let delivery_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO jobs (id, workspace_id, job_type, queue_name, payload, max_attempts) VALUES ($1, $2, 'webhook.deliver', 'webhooks', $3, $4)"
        ).bind(job_id).bind(workspace_id).bind(serde_json::json!({"delivery_id": delivery_id})).bind(max_attempts)
            .execute(&mut *tx).await?;
        let row = sqlx::query_as::<_, DeliveryRow>(
            r#"
            INSERT INTO webhook_deliveries (id, workspace_id, event_id, endpoint_id, job_id)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, event_id, endpoint_id, job_id, status::text AS status,
                      attempt_count, last_status_code, last_error, delivered_at,
                      created_at, updated_at
            "#,
        )
        .bind(delivery_id)
        .bind(workspace_id)
        .bind(original.event_id)
        .bind(original.endpoint_id)
        .bind(job_id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(row.try_into()?))
    }
}

async fn fetch_event_deliveries(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    event_id: Uuid,
) -> Result<Vec<WebhookDelivery>, StorageError> {
    sqlx::query_as::<_, DeliveryRow>(
        r#"
        SELECT id, event_id, endpoint_id, job_id, status::text AS status,
               attempt_count, last_status_code, last_error, delivered_at,
               created_at, updated_at
        FROM webhook_deliveries WHERE event_id = $1 ORDER BY id
        "#,
    )
    .bind(event_id)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(TryInto::try_into)
    .collect()
}

#[derive(Debug, FromRow)]
struct EndpointRow {
    id: Uuid,
    name: String,
    url: String,
    enabled: bool,
    event_types: Vec<String>,
    secret_version: i32,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    archived_at: Option<DateTime<Utc>>,
}
impl From<EndpointRow> for WebhookEndpoint {
    fn from(row: EndpointRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            url: row.url,
            enabled: row.enabled,
            event_types: row.event_types,
            secret_version: row.secret_version,
            created_at: row.created_at,
            updated_at: row.updated_at,
            archived_at: row.archived_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct EventRow {
    id: Uuid,
    event_id: String,
    event_type: String,
    data: Value,
    created_at: DateTime<Utc>,
}
impl From<EventRow> for WebhookEvent {
    fn from(row: EventRow) -> Self {
        Self {
            id: row.id,
            event_id: row.event_id,
            event_type: row.event_type,
            data: row.data,
            created_at: row.created_at,
        }
    }
}
#[derive(Debug, FromRow)]
struct ExistingEventRow {
    #[sqlx(flatten)]
    event: EventRow,
    payload_bytes: Vec<u8>,
}

#[derive(Debug, FromRow)]
struct DeliveryRow {
    id: Uuid,
    event_id: Uuid,
    endpoint_id: Uuid,
    job_id: Uuid,
    status: String,
    attempt_count: i32,
    last_status_code: Option<i32>,
    last_error: Option<String>,
    delivered_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}
impl TryFrom<DeliveryRow> for WebhookDelivery {
    type Error = StorageError;
    fn try_from(row: DeliveryRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            event_id: row.event_id,
            endpoint_id: row.endpoint_id,
            job_id: row.job_id,
            status: parse_delivery_status(&row.status)?,
            attempt_count: row.attempt_count,
            last_status_code: row.last_status_code,
            last_error: row.last_error,
            delivered_at: row.delivered_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[derive(Debug, FromRow)]
struct DeliveryContextRow {
    #[sqlx(flatten)]
    delivery: DeliveryRow,
    external_event_id: String,
    event_type: String,
    payload_bytes: Vec<u8>,
    endpoint_url: String,
    encrypted_secret: Vec<u8>,
    secret_nonce: Vec<u8>,
}
impl TryFrom<DeliveryContextRow> for DeliveryContext {
    type Error = StorageError;
    fn try_from(row: DeliveryContextRow) -> Result<Self, Self::Error> {
        Ok(Self {
            delivery: row.delivery.try_into()?,
            external_event_id: row.external_event_id,
            event_type: row.event_type,
            payload_bytes: row.payload_bytes,
            endpoint_url: row.endpoint_url,
            encrypted_secret: row.encrypted_secret,
            secret_nonce: row.secret_nonce,
        })
    }
}

#[derive(Debug, FromRow)]
struct DeliveryAttemptRow {
    id: Uuid,
    delivery_id: Uuid,
    attempt_number: i32,
    status_code: Option<i32>,
    succeeded: bool,
    retryable: bool,
    response_body: Option<String>,
    error_message: Option<String>,
    created_at: DateTime<Utc>,
}
impl From<DeliveryAttemptRow> for WebhookDeliveryAttempt {
    fn from(row: DeliveryAttemptRow) -> Self {
        Self {
            id: row.id,
            delivery_id: row.delivery_id,
            attempt_number: row.attempt_number,
            status_code: row.status_code,
            succeeded: row.succeeded,
            retryable: row.retryable,
            response_body: row.response_body,
            error_message: row.error_message,
            created_at: row.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct ReplayRow {
    event_id: Uuid,
    endpoint_id: Uuid,
}

fn parse_delivery_status(value: &str) -> Result<WebhookDeliveryStatus, StorageError> {
    match value {
        "PENDING" => Ok(WebhookDeliveryStatus::Pending),
        "RETRY_SCHEDULED" => Ok(WebhookDeliveryStatus::RetryScheduled),
        "DELIVERED" => Ok(WebhookDeliveryStatus::Delivered),
        "DEAD_LETTER" => Ok(WebhookDeliveryStatus::DeadLetter),
        other => Err(StorageError::InvalidDeliveryStatus(other.to_owned())),
    }
}
