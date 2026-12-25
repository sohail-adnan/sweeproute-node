mod api;
mod auth;
mod cloud;
mod create2;
mod db;
mod sweeper;
mod watcher;
mod webhooks;

use std::{collections::HashMap, env, sync::Arc};

use api::{build_router, load_init_code_hash, NodeState};
use auth::random_hex;
use cloud::CloudFailoverClient;
use create2::parse_address;
use db::NodeDb;
use tokio::sync::watch;
use tracing::{info, warn};

fn env_non_empty(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.trim().is_empty())
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "sweeproute_node=info,tower_http=info".into()),
        )
        .init();

    let db = match env_non_empty("DATABASE_URL") {
        Some(url) => match NodeDb::connect(&url, 12).await {
            Ok(store) => {
                if let Err(e) = store.migrate().await {
                    warn!("migration warning: {e}");
                }
                info!("PostgreSQL connected & migrated");
                Some(store)
            }
            Err(e) => {
                warn!("PostgreSQL unavailable ({e}); running degraded");
                None
            }
        },
        None => {
            warn!("DATABASE_URL not set; running UI/health mode only");
            None
        }
    };

    let session_secret = env_non_empty("SESSION_SECRET")
        .unwrap_or_else(|| {
            warn!("SESSION_SECRET not set; generating ephemeral key");
            random_hex(32)
        })
        .into_bytes();

    let mut factories = HashMap::new();
    for (chain_id, var, fallback) in [
        (8453u64, "BASE_FACTORY", "0x1000000000000000000000000000000000000001"),
        (84532u64, "BASE_SEPOLIA_FACTORY", "0x1000000000000000000000000000000000000001"),
        (56u64, "BSC_FACTORY", "0x1000000000000000000000000000000000000001"),
        (97u64, "BSC_TESTNET_FACTORY", "0x1000000000000000000000000000000000000001"),
    ] {
        let raw = env_non_empty(var).unwrap_or_else(|| fallback.to_string());
        if let Ok(addr) = parse_address(&raw) {
            factories.insert(chain_id, addr);
        }
    }

    let chain_rpcs = watcher::load_chain_rpcs();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // Spawn Stage 4 background workers when PostgreSQL is connected.
    let mut worker_handles = Vec::new();
    if let Some(ref store) = db {
        worker_handles.push(tokio::spawn(watcher::run_watcher_loop(
            store.clone(),
            chain_rpcs.clone(),
            shutdown_rx.clone(),
        )));
        worker_handles.push(tokio::spawn(sweeper::run_sweeper_loop(
            store.clone(),
            factories.clone(),
            shutdown_rx.clone(),
        )));
        worker_handles.push(tokio::spawn(webhooks::run_webhook_loop(
            store.clone(),
            shutdown_rx.clone(),
        )));
    }

    let cloud_urls = env_non_empty("CLOUD_CONTROL_PLANE_URLS").unwrap_or_default();
    let state = Arc::new(NodeState {
        db,
        valkey_url: env_non_empty("VALKEY_URL"),
        session_secret,
        init_code_hash: load_init_code_hash(env_non_empty("INIT_CODE_HASH")),
        factories,
        chain_rpcs,
        cloud: CloudFailoverClient::from_csv(&cloud_urls),
    });

    let port: u16 = env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8080);
    let bind = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .expect("failed to bind TCP listener");
    info!(%bind, "sweeproute-node listening (UI + API + Stage 4 workers)");

    axum::serve(listener, build_router(state))
        .with_graceful_shutdown(shutdown_signal(shutdown_tx))
        .await
        .expect("server error");

    for handle in worker_handles {
        let _ = handle.await;
    }
    info!("all workers stopped cleanly");
}

async fn shutdown_signal(shutdown_tx: watch::Sender<bool>) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        let _ = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    let _ = shutdown_tx.send(true);
    info!("graceful shutdown signal broadcast to workers");
}
