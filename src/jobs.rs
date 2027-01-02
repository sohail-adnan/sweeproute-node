//! Background jobs on apalis with Postgres storage (feature `jobs`,
//! off by default: no worker, no routes and no apalis dependency in
//! a default or minimal build).
//!
//! Library: apalis `=0.6.2` plus apalis-sql `=0.6.2` with the
//! `postgres` feature, MIT licence
//! (https://docs.rs/crate/apalis/0.6.2). In 0.6 the Postgres backend
//! is the separate apalis-sql crate; the apalis crate itself has no
//! `postgres` feature. Apalis owns its queue schema, created by
//! `PostgresStorage::setup`; this node ships no hand-written job
//! table migration.
//!
//! Dedicated pool and bookkeeping schema (issue 405): `setup` runs
//! apalis-sql's own sqlx migrator (the crate's default features
//! include `migrate`), and sqlx 0.8's Postgres migrator hardcodes
//! one bookkeeping table name, `_sqlx_migrations`, with no way to
//! rename it. Two sqlx migrators therefore cannot share one
//! bookkeeping table in one database: the node's migrator records
//! versions 1, 2, 3... in `public._sqlx_migrations`, and apalis's
//! migrator then fails validation with "migration 1 was previously
//! applied but is missing in the resolved migrations". So the jobs
//! worker never touches the main pool: it uses a small dedicated
//! pool whose every connection sets
//! `search_path TO apalis_jobs, public`, and `setup_jobs_schema`
//! creates the `apalis_jobs` schema first. Apalis's migrator then
//! records its timestamp versions in
//! `apalis_jobs._sqlx_migrations`, leaving the node's own
//! bookkeeping in `public` untouched, while the library's
//! migrations still create the schema-qualified `apalis` schema
//! and its tables. The search path is load-bearing for one more
//! reason: apalis's migrations create every object
//! schema-qualified except the unqualified helper `generate_ulid()`,
//! which `apalis.push_job` calls unqualified from its PL/pgSQL
//! body. PL/pgSQL resolves that name at execution time through the
//! session search path, so the helper lands in `apalis_jobs`
//! (the first schema on the path) and only jobs-pool sessions —
//! the only sessions that run apalis storage calls — are
//! guaranteed to resolve it.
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
//!
//! With the `email-outbox` feature, a second real job exists:
//! `SendEmailOutbox` drains the `email_outbox` table through the
//! one operator-configured SMTP provider (see
//! `crate::email_outbox`). A send failure is a failed job: the
//! rows stay pending and apalis retries, exactly like a database
//! error here — never a fake success.

use apalis::prelude::*;
use apalis_sql::postgres::PostgresStorage;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use sqlx::{postgres::PgPoolOptions, Executor, PgPool};
use tokio::sync::watch;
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
    /// Drain the email outbox through the configured provider
    /// (feature `email-outbox`).
    #[cfg(feature = "email-outbox")]
    SendEmailOutbox,
}

/// Why a job failed. The handler returns any of these to apalis
/// as a failed job; no variant is ever swallowed into success.
#[derive(Debug)]
pub enum JobError {
    /// A database step failed.
    Db(sqlx::Error),
    /// The email drain failed (feature `email-outbox`).
    #[cfg(feature = "email-outbox")]
    Email(crate::email_outbox::EmailError),
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Db(error) => write!(f, "job database error: {error}"),
            #[cfg(feature = "email-outbox")]
            Self::Email(error) => write!(f, "job email error: {error}"),
        }
    }
}

impl std::error::Error for JobError {}

impl NodeJob {
    /// Run the job against the real database. Returns how many
    /// rows the job processed. Errors propagate: no fake success.
    pub async fn execute(&self, db: &NodeDb) -> Result<u64, JobError> {
        match self {
            Self::ExpireStalePayments => db.expire_stale_payments().await.map_err(JobError::Db),
            #[cfg(feature = "email-outbox")]
            Self::SendEmailOutbox => crate::email_outbox::run_send_job(db)
                .await
                .map_err(JobError::Email),
        }
    }
}

/// Apalis handler: a plain async function (apalis 0.6 model), with
/// the database injected as worker data.
async fn handle(job: NodeJob, db: Data<NodeDb>) -> Result<(), Error> {
    match job.execute(&db).await {
        Ok(processed) => {
            info!(processed, "jobs: job done");
            Ok(())
        }
        Err(err) => Err(Error::Failed(Arc::new(Box::new(err)))),
    }
}

/// Enqueue one expiry job. The caller owns retry policy; enqueueing
/// is a single insert into the apalis queue table, so it is safe to
/// call from any producer that already holds the pool.
pub async fn enqueue_expire_stale_payments(pool: &PgPool) -> Result<(), sqlx::Error> {
    let mut storage = PostgresStorage::<NodeJob>::new(pool.clone());
    storage.push(NodeJob::ExpireStalePayments).await.map(|_| ())
}

/// Enqueue one email-outbox drain (feature `email-outbox`).
/// Producers enqueue after writing outbox rows; the startup
/// enqueue in [`run_jobs_loop`] covers rows queued while the
/// node was down.
#[cfg(feature = "email-outbox")]
pub async fn enqueue_send_email_outbox(pool: &PgPool) -> Result<(), sqlx::Error> {
    let mut storage = PostgresStorage::<NodeJob>::new(pool.clone());
    storage.push(NodeJob::SendEmailOutbox).await.map(|_| ())
}

/// Bookkeeping schema for apalis's own sqlx migrator (see the
/// module doc comment): its `_sqlx_migrations` table lives here,
/// never in `public` next to the node's own migration history.
const JOBS_BOOKKEEPING_SCHEMA: &str = "apalis_jobs";

/// Build the jobs worker's dedicated pool from the main pool's
/// connect options. Every connection in this pool sets
/// `search_path TO apalis_jobs, public`, so apalis's sqlx migrator
/// records its versions in `apalis_jobs._sqlx_migrations` and its
/// unqualified `generate_ulid()` helper is created in — and at
/// runtime resolved from — `apalis_jobs`. Kept small: the worker
/// and its startup enqueues are the only users.
fn build_jobs_pool(main_pool: &PgPool) -> PgPool {
    let options = main_pool.connect_options().as_ref().clone();
    PgPoolOptions::new()
        .max_connections(4)
        .after_connect(|conn, _meta| {
            Box::pin(async move {
                conn.execute("SET search_path TO apalis_jobs, public")
                    .await?;
                Ok(())
            })
        })
        .connect_lazy_with(options)
}

/// Create the bookkeeping schema, then run apalis's own schema
/// setup (`PostgresStorage::setup`, the library's sqlx migrator)
/// against the jobs pool. Idempotent: both steps are safe to run
/// on every startup.
async fn setup_jobs_schema(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(&format!(
        "CREATE SCHEMA IF NOT EXISTS {JOBS_BOOKKEEPING_SCHEMA}"
    ))
    .execute(pool)
    .await?;
    PostgresStorage::<()>::setup(pool).await
}

/// Worker loop spawned by `main` only while the `jobs` module is
/// enabled. Sets up the apalis schema, enqueues the startup expiry
/// job, then runs the worker until the shutdown signal.
pub async fn run_jobs_loop(db: NodeDb, mut shutdown_rx: watch::Receiver<bool>) {
    let pool = build_jobs_pool(&db.pool());
    if let Err(err) = setup_jobs_schema(&pool).await {
        error!(error = %err, "jobs: apalis schema setup failed; worker not started");
        return;
    }
    if let Err(err) = enqueue_expire_stale_payments(&pool).await {
        error!(error = %err, "jobs: startup enqueue failed; worker not started");
        return;
    }
    #[cfg(feature = "email-outbox")]
    if let Err(err) = enqueue_send_email_outbox(&pool).await {
        error!(error = %err, "jobs: startup email enqueue failed; worker not started");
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
mod tests;
