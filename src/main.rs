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
use create2::{parse_address, ZERO_ADDRESS};
use db::NodeDb;
use tokio::sync::watch;
use tracing::{info, warn};

fn env_non_empty(key: &str) -> Option<String> {
    env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "sweeproute_node=info,tower_http=info".into()),
        )
        .init();

    // Fail closed if DATABASE_URL is missing or unreachable.
    let db_url = env_non_empty("DATABASE_URL")
        .expect("FATAL: DATABASE_URL must be set (fail-closed)");
    let db = NodeDb::connect(&db_url, 12)
        .await
        .expect("FATAL: failed to connect to PostgreSQL");
    db.migrate().await.expect("FATAL: PostgreSQL migration failed");
    info!("PostgreSQL connected & migrated");

    let session_secret = env_non_empty("SESSION_SECRET")
        .unwrap_or_else(|| {
            warn!("SESSION_SECRET not set; generating ephemeral key");
            random_hex(32)
        })
        .into_bytes();

    // Refuse startup with zero/fake factory addresses unless ALLOW_DEV_DEFAULTS=true.
    let allow_dev = env::var("ALLOW_DEV_DEFAULTS").map(|v| v == "true").unwrap_or(false);
    let mut factories = HashMap::new();
    for (chain_id, var) in [
        (8453u64, "BASE_FACTORY"),
        (84532u64, "BASE_SEPOLIA_FACTORY"),
        (56u64, "BSC_FACTORY"),
        (97u64, "BSC_TESTNET_FACTORY"),
    ] {
        if let Some(raw) = env_non_empty(var) {
            let addr = parse_address(&raw).expect("invalid factory address format");
            if addr != ZERO_ADDRESS {
                factories.insert(chain_id, addr);
            }
        } else if allow_dev && chain_id == 84532 {
            factories.insert(chain_id, parse_address("0x1000000000000000000000000000000000000001").unwrap());
        }
    }
    if factories.is_empty() {
        panic!("FATAL: configure at least one real SweepFactory address (BASE_FACTORY, BSC_FACTORY, BASE_SEPOLIA_FACTORY, or BSC_TESTNET_FACTORY)");
    }

    let chain_rpcs = watcher::load_chain_rpcs();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let worker_handles = vec![
        tokio::spawn(watcher::run_watcher_loop(db.clone(), chain_rpcs.clone(), shutdown_rx.clone())),
        tokio::spawn(sweeper::run_sweeper_loop(db.clone(), factories.clone(), chain_rpcs.clone(), shutdown_rx.clone())),
        tokio::spawn(webhooks::run_webhook_loop(db.clone(), session_secret.clone(), shutdown_rx.clone())),
    ];

    let state = Arc::new(NodeState {
        db,
        valkey_url: env_non_empty("VALKEY_URL"),
        setup_token: env_non_empty("SETUP_TOKEN"),
        allowed_origin: env_non_empty("ALLOWED_ORIGIN"),
        session_secret,
        init_code_hash: load_init_code_hash(env_non_empty("INIT_CODE_HASH")),
        factories,
        bsc_testnet_usdt: env_non_empty("BSC_TESTNET_USDT"),
        chain_rpcs,
        cloud: CloudFailoverClient::from_csv(&env_non_empty("CLOUD_CONTROL_PLANE_URLS").unwrap_or_default()),
        rate_limiter: std::sync::Arc::new(std::sync::Mutex::new(crate::auth::RateLimiter::new(60, 60))),
    });

    let port: u16 = env::var("PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(8080);
    let bind = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&bind).await.expect("bind failed");
    info!(%bind, "sweeproute-node listening (hardened, fail-closed)");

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
    let ctrl_c = async { let _ = tokio::signal::ctrl_c().await; };
    #[cfg(unix)]
    let terminate = async {
        let _ = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {} }
    let _ = shutdown_tx.send(true);
    info!("graceful shutdown signal broadcast to workers");
}
