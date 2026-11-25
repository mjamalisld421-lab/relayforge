use std::env;

use relayforge_shared::models::WebhookDeliveryStatus;
use relayforge_storage::{
    CreateEndpoint, PublishEvent, RecordDeliveryAttempt, StorageError, WebhookRepository, connect,
    migrate,
};
use serde_json::json;
use uuid::Uuid;

const WORKSPACE_ID: Uuid = Uuid::from_u128(1);

#[tokio::test]
async fn publishing_is_atomic_idempotent_and_replayable() {
    dotenvy::dotenv().ok();
    let database_url = env::var("TEST_DATABASE_URL")
        .expect("TEST_DATABASE_URL must point to the dedicated RelayForge test database");
    let pool = connect(&database_url, 10).await.expect("test database");
    migrate(&pool).await.expect("migrations");
    let mut advisory_lock = pool.acquire().await.expect("advisory lock connection");
    sqlx::query("SELECT pg_advisory_lock(726394001)")
        .execute(&mut *advisory_lock)
        .await
        .expect("test suite advisory lock");
    sqlx::query(
        "TRUNCATE TABLE webhook_delivery_attempts, webhook_deliveries, webhook_events, webhook_endpoints, worker_instances, job_attempts, jobs CASCADE",
    )
    .execute(&pool)
    .await
    .expect("test tables reset");

    let repository = WebhookRepository::new(pool.clone());
    let endpoint = repository
        .create_endpoint(CreateEndpoint {
            id: Uuid::now_v7(),
            workspace_id: WORKSPACE_ID,
            name: "billing receiver".to_owned(),
            url: "https://hooks.example.com/events".to_owned(),
            enabled: true,
            event_types: vec!["invoice.paid".to_owned()],
            encrypted_secret: vec![7; 48],
            secret_nonce: vec![8; 12],
        })
        .await
        .expect("endpoint");
    let event_id = Uuid::now_v7();
    let input = PublishEvent {
        id: event_id,
        workspace_id: WORKSPACE_ID,
        event_id: "evt-durable-1".to_owned(),
        event_type: "invoice.paid".to_owned(),
        data: json!({"invoice": "inv_1"}),
        payload_bytes: br#"{"event_id":"evt-durable-1","event_type":"invoice.paid","data":{"invoice":"inv_1"}}"#.to_vec(),
        max_attempts: 3,
    };
    let published = repository.publish(input.clone()).await.expect("publish");
    assert!(!published.existing);
    assert_eq!(published.deliveries.len(), 1);
    assert_eq!(published.deliveries[0].endpoint_id, endpoint.id);

    let duplicate = repository.publish(input.clone()).await.expect("duplicate");
    assert!(duplicate.existing);
    assert_eq!(duplicate.deliveries, published.deliveries);
    let job_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM jobs WHERE job_type = 'webhook.deliver'")
            .fetch_one(&pool)
            .await
            .expect("job count");
    assert_eq!(
        job_count, 1,
        "idempotent publication must not duplicate jobs"
    );

    let conflict = repository
        .publish(PublishEvent {
            data: json!({"invoice": "different"}),
            payload_bytes: br#"{"different":true}"#.to_vec(),
            ..input
        })
        .await
        .expect_err("same event id with different bytes must conflict");
    assert!(matches!(conflict, StorageError::EventConflict));

    let delivery = &published.deliveries[0];
    repository
        .record_attempt(RecordDeliveryAttempt {
            delivery_id: delivery.id,
            attempt_number: 3,
            max_attempts: 3,
            status_code: Some(500),
            succeeded: false,
            retryable: true,
            response_body: Some("failed"),
            error_message: Some("receiver error"),
        })
        .await
        .expect("dead-letter attempt");
    let dead = repository
        .get_delivery(WORKSPACE_ID, delivery.id)
        .await
        .expect("lookup")
        .expect("delivery");
    assert_eq!(dead.status, WebhookDeliveryStatus::DeadLetter);
    let replay = repository
        .replay_delivery(WORKSPACE_ID, dead.id, 5)
        .await
        .expect("replay")
        .expect("dead delivery can replay");
    assert_ne!(replay.id, dead.id);
    assert_eq!(replay.status, WebhookDeliveryStatus::Pending);
}
