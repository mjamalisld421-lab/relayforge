mod jobs;
mod operations;
mod security;
mod webhooks;
mod worker;

use std::time::Duration;

pub use jobs::{CreateJobOutcome, JobListFilter, JobRepository, NewJob, StorageError};
pub use operations::{OperationsRepository, OverviewMetrics, WorkerView};
pub use security::{
    ApiKeySummary, NewApiKey, RegisteredAccount, SecurityIdentity, SecurityRepository,
    SessionSummary, UserCredential, UserProfile, Workspace, WorkspaceMember, WorkspaceRole,
};
use sqlx::{PgPool, postgres::PgPoolOptions};
pub use webhooks::{
    CreateEndpoint, DeliveryContext, PublishEvent, PublishEventOutcome, RecordDeliveryAttempt,
    WebhookRepository,
};
pub use worker::{
    AttemptFailureStatus, ClaimedJob, FailureDisposition, JobFailure, LeaseOutcome,
    WorkerRepository,
};

pub async fn connect(database_url: &str, max_connections: u32) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect(database_url)
        .await
}

pub fn connect_lazy(database_url: &str, max_connections: u32) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect_lazy(database_url)
}

pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}
