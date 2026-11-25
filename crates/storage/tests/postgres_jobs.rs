use std::env;

use relayforge_storage::{
    CreateJobOutcome, JobRepository, NewJob, OperationsRepository, StorageError, connect, migrate,
};
use serde_json::json;
use tokio::task::JoinSet;
use uuid::Uuid;

const WORKSPACE_ID: Uuid = Uuid::from_u128(1);

#[tokio::test]
async fn postgres_migrations_persistence_constraints_and_idempotency_race() {
    dotenvy::dotenv().ok();
    let database_url = env::var("TEST_DATABASE_URL")
        .expect("TEST_DATABASE_URL must point to the dedicated RelayForge test database");
    let pool = connect(&database_url, 20)
        .await
        .expect("test database should be reachable");
    migrate(&pool).await.expect("migrations should run");
    let mut advisory_lock = pool.acquire().await.expect("advisory lock connection");
    sqlx::query("SELECT pg_advisory_lock(726394001)")
        .execute(&mut *advisory_lock)
        .await
        .expect("test suite advisory lock");
    sqlx::query("TRUNCATE TABLE job_attempts, jobs CASCADE")
        .execute(&pool)
        .await
        .expect("test tables should reset");

    let repository = JobRepository::new(pool.clone());
    let key = format!("integration-race-{}", Uuid::new_v4());
    let fingerprint = NewJob::fingerprint(
        "data.transform",
        "integration",
        &json!({"records": [{"value": 1}]}),
        0,
        None,
        3,
    );

    let mut tasks = JoinSet::new();
    for _ in 0..16 {
        let repository = repository.clone();
        let key = key.clone();
        let fingerprint = fingerprint.clone();
        tasks.spawn(async move {
            repository
                .create(NewJob {
                    id: Uuid::now_v7(),
                    workspace_id: WORKSPACE_ID,
                    job_type: "data.transform".to_owned(),
                    queue_name: "integration".to_owned(),
                    payload: json!({"records": [{"value": 1}]}),
                    priority: 0,
                    scheduled_at: None,
                    max_attempts: 3,
                    idempotency_key: Some(key),
                    request_fingerprint: Some(fingerprint),
                })
                .await
        });
    }

    let mut created = 0;
    let mut existing = 0;
    let mut job_id = None;
    while let Some(result) = tasks.join_next().await {
        match result
            .expect("idempotency task should not panic")
            .expect("create should succeed")
        {
            CreateJobOutcome::Created(job) => {
                created += 1;
                job_id = Some(job.id);
            }
            CreateJobOutcome::Existing(job) => {
                existing += 1;
                job_id.get_or_insert(job.id);
                assert_eq!(job_id, Some(job.id));
            }
        }
    }
    assert_eq!(created, 1);
    assert_eq!(existing, 15);

    let job_id = job_id.expect("a job should have been returned");
    let persisted = repository
        .get(WORKSPACE_ID, job_id)
        .await
        .expect("get should succeed")
        .expect("job should persist");
    assert_eq!(persisted.id, job_id);

    let conflict = repository
        .create(NewJob {
            id: Uuid::now_v7(),
            workspace_id: WORKSPACE_ID,
            job_type: "data.transform".to_owned(),
            queue_name: "integration".to_owned(),
            payload: json!({"records": [{"value": 999}]}),
            priority: 0,
            scheduled_at: None,
            max_attempts: 3,
            idempotency_key: Some(key),
            request_fingerprint: Some(vec![0; 32]),
        })
        .await;
    assert!(matches!(conflict, Err(StorageError::IdempotencyConflict)));

    let invalid = sqlx::query(
        r#"
        INSERT INTO jobs (id, workspace_id, job_type, queue_name, payload, max_attempts)
        VALUES ($1, $2, 'report.generate', 'integration', '{}'::jsonb, 0)
        "#,
    )
    .bind(Uuid::now_v7())
    .bind(WORKSPACE_ID)
    .execute(&pool)
    .await;
    assert!(
        invalid.is_err(),
        "database constraints must reject zero max_attempts"
    );

    let operations = OperationsRepository::new(pool.clone());
    let metrics = operations
        .overview(WORKSPACE_ID)
        .await
        .expect("overview metrics should query real tenant data");
    assert_eq!(metrics.total_jobs, 1);
    assert_eq!(metrics.queued_jobs, 1);
    assert_eq!(metrics.running_jobs, 0);

    let worker_id = format!("operations-test-{}", Uuid::new_v4());
    sqlx::query("INSERT INTO worker_instances(worker_id, queues, concurrency) VALUES ($1, $2, 2)")
        .bind(&worker_id)
        .bind(vec!["integration"])
        .execute(&pool)
        .await
        .expect("worker fixture should insert");
    let workers = operations.workers().await.expect("workers should list");
    let worker = workers
        .iter()
        .find(|worker| worker.worker_id == worker_id)
        .expect("inserted worker should be returned");
    assert_eq!(worker.concurrency, 2);
    assert_eq!(worker.active_jobs, 0);
    assert!(worker.active);
}
