use std::env;

use chrono::{Duration, Utc};
use relayforge_storage::{
    CreateEndpoint, CreateJobOutcome, JobRepository, NewApiKey, NewJob, SecurityRepository,
    WebhookRepository, WorkspaceRole, connect, migrate,
};
use serde_json::json;
use tokio::task::JoinSet;
use uuid::Uuid;

#[tokio::test]
async fn sessions_keys_tenant_isolation_and_rate_limits_are_enforced() {
    dotenvy::dotenv().ok();
    let database_url = env::var("TEST_DATABASE_URL").expect("dedicated test database");
    let pool = connect(&database_url, 30).await.expect("test database");
    migrate(&pool).await.expect("migrations");
    let mut advisory_lock = pool.acquire().await.expect("advisory lock connection");
    sqlx::query("SELECT pg_advisory_lock(726394001)")
        .execute(&mut *advisory_lock)
        .await
        .expect("suite lock");
    sqlx::query("TRUNCATE TABLE sessions,api_keys,audit_logs,rate_limit_windows,workspace_memberships,users,webhook_delivery_attempts,webhook_deliveries,webhook_events,webhook_endpoints,worker_instances,job_attempts,jobs CASCADE").execute(&pool).await.expect("reset");
    sqlx::query("DELETE FROM workspaces WHERE id <> '00000000-0000-0000-0000-000000000001'")
        .execute(&pool)
        .await
        .expect("workspace reset");

    let security = SecurityRepository::new(pool.clone());
    assert!(
        security
            .bootstrap_owner(
                "owner@example.test",
                "Owner",
                "$argon2id$test-placeholder",
                "Alpha",
                "alpha-workspace"
            )
            .await
            .expect("bootstrap")
    );
    let owner = security
        .credential_by_email("OWNER@example.test")
        .await
        .expect("lookup")
        .expect("owner");
    let alpha = security
        .workspaces_for_user(owner.id)
        .await
        .expect("workspaces")
        .pop()
        .expect("alpha");
    assert_eq!(alpha.role, WorkspaceRole::Owner);

    let registered = security
        .register_account(
            "new-user@example.test",
            "New User",
            "$argon2id$test-placeholder",
            "New User Workspace",
            "new-user-workspace-1234",
            &[41_u8; 32],
            &[42_u8; 32],
            Duration::hours(1),
        )
        .await
        .expect("public registration");
    assert_eq!(registered.workspace.role, WorkspaceRole::Owner);
    assert_ne!(registered.workspace.id, alpha.id);
    assert!(
        !security
            .outbound_webhooks_enabled(registered.workspace.id)
            .await
            .expect("webhook restriction")
    );
    assert!(
        security
            .session_identity(
                &[41_u8; 32],
                Some(&[42_u8; 32]),
                Some(registered.workspace.id)
            )
            .await
            .expect("registered identity")
            .is_some()
    );
    assert!(
        security
            .register_account(
                "NEW-USER@example.test",
                "Duplicate",
                "$argon2id$test-placeholder",
                "Duplicate",
                "duplicate-workspace-1234",
                &[43_u8; 32],
                &[44_u8; 32],
                Duration::hours(1),
            )
            .await
            .is_err(),
        "case-insensitive duplicate registration must fail"
    );
    assert!(
        security
            .change_member_role(alpha.id, owner.id, WorkspaceRole::Viewer)
            .await
            .is_err(),
        "the last owner cannot be demoted"
    );

    let token_hash = vec![1_u8; 32];
    let csrf_hash = vec![2_u8; 32];
    security
        .create_session(owner.id, &token_hash, &csrf_hash, Duration::hours(1))
        .await
        .expect("session");
    let identity = security
        .session_identity(&token_hash, Some(&csrf_hash), Some(alpha.id))
        .await
        .expect("identity")
        .expect("valid session");
    assert_eq!(identity.workspace_id, alpha.id);
    assert!(
        security
            .session_identity(&token_hash, Some(&[9_u8; 32]), Some(alpha.id))
            .await
            .expect("csrf query")
            .is_none()
    );

    let scopes = ["jobs:read".to_owned()];
    let key = security
        .create_api_key(NewApiKey {
            workspace_id: alpha.id,
            user_id: owner.id,
            name: "CI",
            prefix: "rfk_test",
            hash: &[3_u8; 32],
            scopes: &scopes,
            expires_at: Some(Utc::now() + Duration::hours(1)),
        })
        .await
        .expect("key");
    assert!(
        security
            .api_key_identity(&[3_u8; 32])
            .await
            .expect("key auth")
            .is_some()
    );
    assert!(
        security
            .revoke_api_key(alpha.id, key.id)
            .await
            .expect("revoke")
    );
    assert!(
        security
            .api_key_identity(&[3_u8; 32])
            .await
            .expect("revoked auth")
            .is_none()
    );
    assert!(
        security
            .revoke_session(&token_hash)
            .await
            .expect("revoke session")
    );
    assert!(
        security
            .session_identity(&token_hash, None, Some(alpha.id))
            .await
            .expect("revoked session")
            .is_none()
    );
    let expired_hash = vec![4_u8; 32];
    security
        .create_session(owner.id, &expired_hash, &csrf_hash, Duration::hours(1))
        .await
        .expect("expiring session");
    sqlx::query(
        "UPDATE sessions SET expires_at=CURRENT_TIMESTAMP-interval '1 second' WHERE token_hash=$1",
    )
    .bind(&expired_hash)
    .execute(&pool)
    .await
    .expect("expire session");
    assert!(
        security
            .session_identity(&expired_hash, None, Some(alpha.id))
            .await
            .expect("expired session")
            .is_none()
    );

    let beta = Uuid::now_v7();
    sqlx::query("INSERT INTO workspaces(id,name,slug) VALUES($1,'Beta','beta-workspace')")
        .bind(beta)
        .execute(&pool)
        .await
        .expect("beta");
    let jobs = JobRepository::new(pool.clone());
    let same_key = "tenant-local-key".to_owned();
    let alpha_job = create_job(&jobs, alpha.id, same_key.clone()).await;
    let beta_job = create_job(&jobs, beta, same_key).await;
    assert_ne!(alpha_job, beta_job);
    assert!(
        jobs.get(alpha.id, beta_job)
            .await
            .expect("cross tenant read")
            .is_none()
    );
    assert!(
        jobs.request_cancel(alpha.id, beta_job)
            .await
            .expect("cross tenant write")
            .is_none()
    );
    let webhooks = WebhookRepository::new(pool.clone());
    let endpoint = webhooks
        .create_endpoint(CreateEndpoint {
            id: Uuid::now_v7(),
            workspace_id: alpha.id,
            name: "Alpha hook".to_owned(),
            url: "https://hooks.example.test/events".to_owned(),
            enabled: true,
            event_types: vec!["tenant.test".to_owned()],
            encrypted_secret: vec![7; 48],
            secret_nonce: vec![8; 12],
        })
        .await
        .expect("endpoint");
    assert!(
        webhooks
            .get_endpoint(beta, endpoint.id)
            .await
            .expect("cross tenant webhook read")
            .is_none()
    );
    assert!(
        !webhooks
            .archive_endpoint(beta, endpoint.id)
            .await
            .expect("cross tenant webhook write")
    );

    let mut requests = JoinSet::new();
    for _ in 0..20 {
        let security = security.clone();
        requests.spawn(async move {
            security
                .consume_rate_limit("api_key", "concurrent", 5)
                .await
                .expect("limit")
        });
    }
    let mut allowed = 0;
    while let Some(result) = requests.join_next().await {
        if result.expect("task") {
            allowed += 1;
        }
    }
    assert_eq!(
        allowed, 5,
        "database upsert must enforce the limit across concurrent requests"
    );
}

async fn create_job(repository: &JobRepository, workspace_id: Uuid, key: String) -> Uuid {
    let payload = json!({"values":[1,2,3]});
    let outcome = repository
        .create(NewJob {
            id: Uuid::now_v7(),
            workspace_id,
            job_type: "report.generate".to_owned(),
            queue_name: "reports".to_owned(),
            payload: payload.clone(),
            priority: 0,
            scheduled_at: None,
            max_attempts: 3,
            idempotency_key: Some(key),
            request_fingerprint: Some(NewJob::fingerprint(
                "report.generate",
                "reports",
                &payload,
                0,
                None,
                3,
            )),
        })
        .await
        .expect("create");
    match outcome {
        CreateJobOutcome::Created(job) | CreateJobOutcome::Existing(job) => job.id,
    }
}
