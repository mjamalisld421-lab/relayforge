use std::env;

use chrono::{Duration, Utc};
use relayforge_shared::models::JobStatus;
use relayforge_storage::{
    AttemptFailureStatus, CreateJobOutcome, FailureDisposition, JobFailure, JobRepository, NewJob,
    WorkerRepository, connect, migrate,
};
use serde_json::json;
use tokio::task::JoinSet;
use uuid::Uuid;

const WORKSPACE_ID: Uuid = Uuid::from_u128(1);

fn new_job(queue: &str, max_attempts: i32) -> NewJob {
    NewJob {
        id: Uuid::now_v7(),
        workspace_id: WORKSPACE_ID,
        job_type: "report.generate".to_owned(),
        queue_name: queue.to_owned(),
        payload: json!({"values": [1, 2, 3]}),
        priority: 0,
        scheduled_at: None,
        max_attempts,
        idempotency_key: None,
        request_fingerprint: None,
    }
}

#[tokio::test]
async fn worker_claiming_fencing_recovery_retry_and_dead_letter_are_durable() {
    dotenvy::dotenv().ok();
    let database_url = env::var("TEST_DATABASE_URL")
        .expect("TEST_DATABASE_URL must point to the dedicated RelayForge test database");
    let pool = connect(&database_url, 30)
        .await
        .expect("test database should be reachable");
    migrate(&pool).await.expect("migrations should run");
    let mut advisory_lock = pool.acquire().await.expect("advisory lock connection");
    sqlx::query("SELECT pg_advisory_lock(726394001)")
        .execute(&mut *advisory_lock)
        .await
        .expect("test suite advisory lock");
    sqlx::query("TRUNCATE TABLE worker_instances, job_attempts, jobs CASCADE")
        .execute(&pool)
        .await
        .expect("test tables should reset");

    let jobs = JobRepository::new(pool.clone());
    let workers = WorkerRepository::new(pool.clone());
    let race_job = match jobs.create(new_job("claim-race", 3)).await.expect("create") {
        CreateJobOutcome::Created(job) => job,
        CreateJobOutcome::Existing(_) => panic!("job has no idempotency key"),
    };
    let queues = vec!["claim-race".to_owned()];
    let mut claimers = JoinSet::new();
    for index in 0..12 {
        let workers = workers.clone();
        let queues = queues.clone();
        claimers.spawn(async move {
            workers
                .claim_next(&format!("worker-{index}"), &queues, 1)
                .await
        });
    }
    let mut claims = Vec::new();
    while let Some(result) = claimers.join_next().await {
        if let Some(claimed) = result.expect("claimer task").expect("claim query") {
            claims.push(claimed);
        }
    }
    assert_eq!(claims.len(), 1, "only one worker may claim a job");
    assert_eq!(claims[0].job.id, race_job.id);

    let claimed_a = claims.pop().expect("claim exists");
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_eq!(workers.recover_expired(10).await.expect("recover"), 1);
    let claimed_b = workers
        .claim_next("worker-b", &queues, 10)
        .await
        .expect("reclaim")
        .expect("expired job should be reclaimable");
    assert!(claimed_b.job.fencing_token > claimed_a.job.fencing_token);
    assert!(
        !workers
            .complete(&claimed_a, &json!({"stale": true}))
            .await
            .expect("stale completion query"),
        "stale completion must be rejected"
    );
    assert!(
        workers
            .complete(&claimed_b, &json!({"ok": true}))
            .await
            .expect("current completion")
    );
    assert_eq!(
        jobs.get(WORKSPACE_ID, race_job.id)
            .await
            .expect("get")
            .expect("job")
            .status,
        JobStatus::Succeeded
    );

    let retry_job = match jobs
        .create(new_job("retry", 2))
        .await
        .expect("create retry")
    {
        CreateJobOutcome::Created(job) => job,
        CreateJobOutcome::Existing(_) => unreachable!(),
    };
    let retry_queues = vec!["retry".to_owned()];
    let first = workers
        .claim_next("worker-retry", &retry_queues, 10)
        .await
        .unwrap()
        .unwrap();
    let disposition = workers
        .fail(
            &first,
            JobFailure {
                code: "TRANSIENT",
                message: "temporary failure",
                retryable: true,
                retry_delay_seconds: 0,
                attempt_status: AttemptFailureStatus::Failed,
            },
        )
        .await
        .expect("retry failure");
    assert!(matches!(disposition, FailureDisposition::RetryScheduled(_)));
    let second = workers
        .claim_next("worker-retry", &retry_queues, 10)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second.job.attempt_count, 2);
    assert!(
        workers
            .complete(&second, &json!({"recovered": true}))
            .await
            .unwrap()
    );
    assert_eq!(
        jobs.attempts(WORKSPACE_ID, retry_job.id)
            .await
            .unwrap()
            .len(),
        2
    );

    let dead_job = match jobs.create(new_job("dead", 1)).await.expect("create dead") {
        CreateJobOutcome::Created(job) => job,
        CreateJobOutcome::Existing(_) => unreachable!(),
    };
    let dead = workers
        .claim_next("worker-dead", &["dead".to_owned()], 10)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        workers
            .fail(
                &dead,
                JobFailure {
                    code: "PERMANENT",
                    message: "not retryable",
                    retryable: false,
                    retry_delay_seconds: 0,
                    attempt_status: AttemptFailureStatus::Failed,
                },
            )
            .await
            .unwrap(),
        FailureDisposition::DeadLetter
    );
    assert_eq!(
        jobs.get(WORKSPACE_ID, dead_job.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        JobStatus::DeadLetter
    );
    let replayed = jobs
        .retry_dead_letter(WORKSPACE_ID, dead_job.id)
        .await
        .expect("manual retry query")
        .expect("dead-letter job should be replayable");
    assert_eq!(replayed.status, JobStatus::Queued);
    assert_eq!(replayed.max_attempts, 2);
    let cancelled = jobs
        .request_cancel(WORKSPACE_ID, dead_job.id)
        .await
        .expect("cancel query")
        .expect("queued replay should be cancellable");
    assert_eq!(cancelled.status, JobStatus::Cancelled);

    let mut scheduled = new_job("scheduled", 3);
    scheduled.scheduled_at = Some(Utc::now() + Duration::minutes(5));
    jobs.create(scheduled).await.expect("create scheduled");
    assert!(
        workers
            .claim_next("worker-scheduled", &["scheduled".to_owned()], 10)
            .await
            .unwrap()
            .is_none(),
        "future jobs must not be claimed"
    );
}
