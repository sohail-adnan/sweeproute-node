//! Background job vocabulary, plus the apalis worker that runs it
//! on a Postgres queue (feature `jobs`, off by default: no worker,
//! no routes and no apalis dependency in a default or minimal
//! build). The vocabulary — [`NodeJob`] and its `execute` handler —
//! is always compiled, so every scheduler runs the identical
//! handler: the apalis worker under the feature, and the watcher
//! tick in a default build. Only the queue, the worker and the
//! apalis dependency are feature-gated.
//!
//! Library: apalis `=0.6.2` plus apalis-sql `=0.6.2` with the
//! `postgres` feature, MIT licence
//! (https://docs.rs/crate/apalis/0.6.2). In 0.6 the Postgres backend
//! is the separate apalis-sql crate; the apalis crate itself has no
//! `postgres` feature. Apalis owns its queue schema, created by
//! `PostgresStorage::setup`; this node ships no hand-written job
//! table migration.
//!
//! Honest scope: exactly one real job exists today.
//! `ExpireStalePayments` runs the same transactional expiry the
//! watcher tick runs (`NodeDb::expire_stale_payments`): due payments
//! move to `expired` and the `payment.expired` outbox row plus audit
//! row are written in the same transaction. Running it twice is
//! safe because the update only matches payments still `pending` or
//! `scanning`. There is no webhook, chain-sync or notification job:
//! those handlers did not exist, and a sleeping placeholder that
//! returns success would silently drop real work. Add a job variant
//! only together with its real handler.
//!
//! Wiring: when the feature is compiled in and the `jobs` module is
//! enabled at runtime, `main` spawns [`run_jobs_loop`], which sets
//! up the apalis schema, enqueues one expiry job for startup, and
//! runs the worker until shutdown. A database failure at setup or
//! enqueue is logged and the worker does not start; a handler
//! database error is returned to apalis as a failed job, never
//! reported as success.

#[cfg(feature = "jobs")]
use apalis::prelude::*;
#[cfg(feature = "jobs")]
use apalis_sql::postgres::PostgresStorage;
use serde::{Deserialize, Serialize};
#[cfg(feature = "jobs")]
use std::sync::Arc;

#[cfg(feature = "jobs")]
use sqlx::PgPool;
#[cfg(feature = "jobs")]
use tokio::sync::watch;
#[cfg(feature = "jobs")]
use tracing::{error, info};

use crate::db::NodeDb;

/// One unit of background work. Serialized as JSON into the apalis
/// Postgres queue; the `kind` tag keeps old payloads readable when
/// variants are added later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodeJob {
    /// Expire every payment past its deadline (idempotent).
    ExpireStalePayments,
}

impl NodeJob {
    /// Run the job against the real database. Returns how many
    /// payments expired. Errors propagate: no fake success.
    pub async fn execute(&self, db: &NodeDb) -> Result<u64, sqlx::Error> {
        match self {
            Self::ExpireStalePayments => db.expire_stale_payments().await,
        }
    }
}

/// Apalis handler: a plain async function (apalis 0.6 model), with
/// the database injected as worker data.
#[cfg(feature = "jobs")]
async fn handle(job: NodeJob, db: Data<NodeDb>) -> Result<(), Error> {
    match job.execute(&db).await {
        Ok(expired) => {
            info!(expired, "jobs: expire-stale-payments done");
            Ok(())
        }
        Err(err) => Err(Error::Failed(Arc::new(Box::new(err)))),
    }
}

/// Enqueue one expiry job. The caller owns retry policy; enqueueing
/// is a single insert into the apalis queue table, so it is safe to
/// call from any producer that already holds the pool.
#[cfg(feature = "jobs")]
pub async fn enqueue_expire_stale_payments(pool: &PgPool) -> Result<(), sqlx::Error> {
    let mut storage = PostgresStorage::<NodeJob>::new(pool.clone());
    storage.push(NodeJob::ExpireStalePayments).await.map(|_| ())
}

/// Worker loop spawned by `main` only while the `jobs` module is
/// enabled. Sets up the apalis schema, enqueues the startup expiry
/// job, then runs the worker until the shutdown signal.
#[cfg(feature = "jobs")]
pub async fn run_jobs_loop(db: NodeDb, mut shutdown_rx: watch::Receiver<bool>) {
    let pool = db.pool();
    if let Err(err) = PostgresStorage::<()>::setup(&pool).await {
        error!(error = %err, "jobs: apalis schema setup failed; worker not started");
        return;
    }
    if let Err(err) = enqueue_expire_stale_payments(&pool).await {
        error!(error = %err, "jobs: startup enqueue failed; worker not started");
        return;
    }
    let worker = WorkerBuilder::new("sweeproute-jobs")
        .data(db)
        .backend(PostgresStorage::<NodeJob>::new(pool))
        .build_fn(handle);
    info!("jobs: apalis worker started");
    tokio::select! {
        result = Monitor::new().register(worker).run() => {
            match result {
                Ok(()) => info!("jobs: apalis worker stopped"),
                Err(err) => error!(error = %err, "jobs: apalis worker failed"),
            }
        }
        _ = shutdown_rx.changed() => {
            info!("jobs: shutdown signal received");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_payload_is_stable_json() {
        let json = serde_json::to_string(&NodeJob::ExpireStalePayments).expect("serialize");
        assert_eq!(json, r#"{"kind":"expire_stale_payments"}"#);
        let back: NodeJob = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, NodeJob::ExpireStalePayments);
        // Unknown kinds fail closed instead of being silently dropped.
        assert!(serde_json::from_str::<NodeJob>(r#"{"kind":"webhook_delivery"}"#).is_err());
    }

    #[tokio::test]
    async fn execute_against_unreachable_db_errors_not_fake_success() {
        // Port 1 on loopback refuses connections: the handler path
        // must surface the database error, never report success.
        let db =
            NodeDb::connect_lazy("postgres://jobs:jobs@127.0.0.1:1/jobs_test").expect("lazy pool");
        let result = NodeJob::ExpireStalePayments.execute(&db).await;
        assert!(result.is_err(), "unreachable db must error, got {result:?}");
    }
}
