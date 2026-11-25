use std::{future::Future, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use rand::random_range;
use relayforge_storage::{
    AttemptFailureStatus, ClaimedJob, FailureDisposition, JobFailure, LeaseOutcome,
    WorkerRepository,
};
use tokio::{task::JoinSet, time::MissedTickBehavior};

use crate::{
    config::WorkerConfig,
    handlers::{HandlerContext, HandlerError, HandlerRegistry},
};

pub struct WorkerEngine {
    config: Arc<WorkerConfig>,
    repository: WorkerRepository,
    handlers: HandlerRegistry,
}

impl WorkerEngine {
    #[must_use]
    pub fn new(
        config: WorkerConfig,
        repository: WorkerRepository,
        handlers: HandlerRegistry,
    ) -> Self {
        Self {
            config: Arc::new(config),
            repository,
            handlers,
        }
    }

    pub async fn run(self, shutdown: impl Future<Output = Result<()>>) -> Result<()> {
        let lease_seconds = duration_seconds_i32(self.config.lease_duration, "lease duration")?;
        self.repository
            .heartbeat(
                &self.config.worker_id,
                &self.config.queues,
                self.config.concurrency as i32,
            )
            .await
            .context("failed to register worker heartbeat")?;

        let mut poll = tokio::time::interval(self.config.poll_interval);
        poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
        poll.reset();
        let mut heartbeat = tokio::time::interval(self.config.heartbeat_interval);
        heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        heartbeat.reset();
        let mut tasks = JoinSet::<Result<()>>::new();
        tokio::pin!(shutdown);

        loop {
            tokio::select! {
                result = &mut shutdown => {
                    result?;
                    tracing::info!(worker_id = %self.config.worker_id, active_jobs = tasks.len(), "shutdown signal received; worker stopped claiming jobs");
                    break;
                }
                Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                    match result {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => tracing::error!(worker_id = %self.config.worker_id, error = ?error, "job task failed"),
                        Err(error) => tracing::error!(worker_id = %self.config.worker_id, error = ?error, "job task panicked or was cancelled"),
                    }
                }
                _ = heartbeat.tick() => {
                    match self.repository.heartbeat(&self.config.worker_id, &self.config.queues, self.config.concurrency as i32).await {
                        Ok(()) => tracing::info!(worker_id = %self.config.worker_id, active_jobs = tasks.len(), "worker heartbeat"),
                        Err(error) => tracing::error!(worker_id = %self.config.worker_id, error = %error, "worker heartbeat failed; will retry"),
                    }
                }
                _ = poll.tick() => {
                    let recovered = match self.repository.recover_expired(100).await {
                        Ok(recovered) => recovered,
                        Err(error) => {
                            tracing::error!(worker_id = %self.config.worker_id, error = %error, "job poll failed; database may be unavailable; will retry");
                            continue;
                        }
                    };
                    if recovered > 0 {
                        tracing::warn!(worker_id = %self.config.worker_id, recovered, "recovered expired job leases");
                    }
                    while tasks.len() < self.config.concurrency {
                        let claimed = match self.repository.claim_next(
                            &self.config.worker_id,
                            &self.config.queues,
                            lease_seconds,
                        ).await {
                            Ok(claimed) => claimed,
                            Err(error) => {
                                tracing::error!(worker_id = %self.config.worker_id, error = %error, "job claim failed; will retry");
                                break;
                            }
                        };
                        let Some(claimed) = claimed else { break };
                        tracing::info!(
                            worker_id = %self.config.worker_id,
                            job_id = %claimed.job.id,
                            job_type = %claimed.job.job_type,
                            attempt = claimed.job.attempt_count,
                            fencing_token = claimed.job.fencing_token,
                            "job claimed"
                        );
                        let repository = self.repository.clone();
                        let config = Arc::clone(&self.config);
                        let handlers = self.handlers.clone();
                        tasks.spawn(async move { execute_claimed(repository, config, handlers, claimed).await });
                    }
                }
            }
        }

        let graceful = async {
            while let Some(result) = tasks.join_next().await {
                if let Err(error) = result.context("job task join failed")? {
                    tracing::error!(worker_id = %self.config.worker_id, error = ?error, "job task failed during shutdown");
                }
            }
            Ok::<(), anyhow::Error>(())
        };
        if tokio::time::timeout(self.config.shutdown_grace, graceful)
            .await
            .is_err()
        {
            tracing::warn!(worker_id = %self.config.worker_id, "shutdown grace elapsed; active tasks will rely on lease recovery");
        }
        if let Err(error) = self.repository.mark_stopped(&self.config.worker_id).await {
            tracing::warn!(worker_id = %self.config.worker_id, error = %error, "could not persist stopped marker");
        }
        Ok(())
    }
}

async fn execute_claimed(
    repository: WorkerRepository,
    config: Arc<WorkerConfig>,
    handlers: HandlerRegistry,
    claimed: ClaimedJob,
) -> Result<()> {
    let lease_seconds = duration_seconds_i32(config.lease_duration, "lease duration")?;
    let handler = handlers.get(&claimed.job.job_type);
    let Some(handler) = handler else {
        persist_failure(
            &repository,
            &config,
            &claimed,
            HandlerError {
                code: "UNKNOWN_JOB_TYPE",
                message: format!("no handler is registered for `{}`", claimed.job.job_type),
                retryable: false,
                retry_after: None,
            },
            AttemptFailureStatus::Failed,
        )
        .await?;
        return Ok(());
    };

    let execution = handler.execute(
        HandlerContext {
            attempt_number: claimed.job.attempt_count,
            max_attempts: claimed.job.max_attempts,
        },
        claimed.job.payload.clone(),
    );
    tokio::pin!(execution);
    let deadline = tokio::time::sleep(config.execution_timeout);
    tokio::pin!(deadline);
    let renewal_period = config.lease_duration / 2;
    let mut renewal = tokio::time::interval(renewal_period);
    renewal.set_missed_tick_behavior(MissedTickBehavior::Delay);
    renewal.tick().await;

    loop {
        tokio::select! {
            result = &mut execution => {
                match result {
                    Ok(result) => {
                        if repository.complete(&claimed, &result).await? {
                            tracing::info!(worker_id = %config.worker_id, job_id = %claimed.job.id, "job succeeded");
                        } else {
                            tracing::warn!(worker_id = %config.worker_id, job_id = %claimed.job.id, fencing_token = claimed.job.fencing_token, "stale completion rejected");
                        }
                    }
                    Err(error) => persist_failure(&repository, &config, &claimed, error, AttemptFailureStatus::Failed).await?,
                }
                return Ok(());
            }
            _ = &mut deadline => {
                persist_failure(&repository, &config, &claimed, HandlerError {
                    code: "EXECUTION_TIMEOUT",
                    message: format!("job exceeded the {} second execution timeout", config.execution_timeout.as_secs()),
                    retryable: true,
                    retry_after: None,
                }, AttemptFailureStatus::TimedOut).await?;
                return Ok(());
            }
            _ = renewal.tick() => {
                match repository.renew_lease(claimed.job.id, &config.worker_id, claimed.job.fencing_token, lease_seconds).await? {
                    LeaseOutcome::Renewed => tracing::debug!(worker_id = %config.worker_id, job_id = %claimed.job.id, "job lease renewed"),
                    LeaseOutcome::CancelRequested => {
                        if repository.cancel_owned(&claimed).await? {
                            tracing::info!(worker_id = %config.worker_id, job_id = %claimed.job.id, "running job cooperatively cancelled");
                        }
                        return Ok(());
                    }
                    LeaseOutcome::Stale => {
                        tracing::warn!(worker_id = %config.worker_id, job_id = %claimed.job.id, fencing_token = claimed.job.fencing_token, "lease ownership lost; discarding handler result");
                        return Ok(());
                    }
                }
            }
        }
    }
}

async fn persist_failure(
    repository: &WorkerRepository,
    config: &WorkerConfig,
    claimed: &ClaimedJob,
    error: HandlerError,
    attempt_status: AttemptFailureStatus,
) -> Result<()> {
    let calculated_retry_delay = retry_delay(
        claimed.job.attempt_count,
        config.retry_base,
        config.retry_max,
    );
    let retry_delay = error
        .retry_after
        .map(|requested| requested.min(config.retry_max).max(calculated_retry_delay))
        .unwrap_or(calculated_retry_delay);
    let retry_delay_seconds = duration_seconds_i32(retry_delay, "retry delay")?;
    match repository
        .fail(
            claimed,
            JobFailure {
                code: error.code,
                message: &error.message,
                retryable: error.retryable,
                retry_delay_seconds,
                attempt_status,
            },
        )
        .await?
    {
        FailureDisposition::RetryScheduled(at) => tracing::warn!(
            worker_id = %config.worker_id, job_id = %claimed.job.id,
            error_code = error.code, retry_at = %at, "job failed; retry scheduled"
        ),
        FailureDisposition::DeadLetter => tracing::error!(
            worker_id = %config.worker_id, job_id = %claimed.job.id,
            error_code = error.code, "job moved to dead letter"
        ),
        FailureDisposition::Stale => tracing::warn!(
            worker_id = %config.worker_id, job_id = %claimed.job.id,
            fencing_token = claimed.job.fencing_token, "stale failure update rejected"
        ),
    }
    Ok(())
}

fn retry_delay(attempt_number: i32, base: Duration, maximum: Duration) -> Duration {
    let exponent = u32::try_from(attempt_number.saturating_sub(1))
        .unwrap_or(0)
        .min(31);
    let uncapped = base
        .as_secs()
        .saturating_mul(2_u64.saturating_pow(exponent));
    let capped = uncapped.min(maximum.as_secs());
    let jitter_ceiling = capped / 4;
    let jitter = if jitter_ceiling == 0 {
        0
    } else {
        random_range(0..=jitter_ceiling)
    };
    Duration::from_secs(capped.saturating_add(jitter).min(maximum.as_secs()))
}

fn duration_seconds_i32(duration: Duration, name: &str) -> Result<i32> {
    i32::try_from(duration.as_secs()).with_context(|| format!("{name} is too large"))
}

#[cfg(test)]
mod tests {
    use std::{env, time::Duration};

    use super::{WorkerEngine, retry_delay};
    use crate::{
        config::{WorkerConfig, WorkerConfigInput},
        handlers::HandlerRegistry,
    };

    #[test]
    fn retry_delay_is_exponential_and_bounded() {
        let base = Duration::from_secs(2);
        let maximum = Duration::from_secs(10);
        let first = retry_delay(1, base, maximum);
        let third = retry_delay(3, base, maximum);
        let late = retry_delay(30, base, maximum);
        assert!((2..=2).contains(&first.as_secs()));
        assert!((8..=10).contains(&third.as_secs()));
        assert_eq!(late, maximum);
    }

    #[tokio::test]
    async fn engine_stops_cleanly_when_shutdown_completes() {
        dotenvy::dotenv().ok();
        let database_url = env::var("TEST_DATABASE_URL")
            .expect("TEST_DATABASE_URL must point to the dedicated test database");
        let config = WorkerConfig::from_values(WorkerConfigInput {
            app_env: Some("test"),
            database_url: Some(&database_url),
            worker_id: Some("shutdown-test-worker"),
            queues: Some("shutdown-test-only"),
            poll_interval_ms: Some("10000"),
            heartbeat_secs: Some("5"),
            lease_secs: Some("30"),
            webhook_master_key: Some(
                "1111111111111111111111111111111111111111111111111111111111111111",
            ),
            ..Default::default()
        })
        .expect("test worker config");
        let pool = relayforge_storage::connect(&database_url, 2)
            .await
            .expect("test database connection");
        relayforge_storage::migrate(&pool)
            .await
            .expect("test migrations");
        let engine = WorkerEngine::new(
            config,
            relayforge_storage::WorkerRepository::new(pool),
            HandlerRegistry::new("test", None),
        );

        tokio::time::timeout(Duration::from_secs(2), engine.run(async { Ok(()) }))
            .await
            .expect("shutdown should not time out")
            .expect("shutdown should be clean");
    }
}
