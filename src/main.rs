mod api;
mod auth;
mod cloud;
mod db;
#[cfg(feature = "escrow")]
mod escrow;
mod health;
mod integrity;
#[cfg(feature = "invoice")]
mod qr;
mod rpc;
mod secrets;
mod signed_config;
mod sweeper;
mod watcher;
mod webhooks;

use std::{collections::HashMap, env, sync::Arc};

use api::{build_router, NodeState, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use auth::random_hex;
use cloud::CloudFailoverClient;
use db::NodeDb;
use integrity::{
    dev_mode_integrity_status, expected_token_decimals, load_init_code_hash_strict,
    run_chain_proof_refresh_loop, verify_chain_factory_on_rpc, ChainIntegrityStatus,
};
use sweeproute_core::evm::{format_eip55, parse_address, ZERO_ADDRESS};
use tokio::sync::watch;
use tracing::{info, warn};

pub(crate) fn env_non_empty(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub(crate) fn env_number_or<T: std::str::FromStr>(key: &str, default: T) -> T {
    env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

pub(crate) fn env_bool_true(key: &str) -> bool {
    env::var(key).is_ok_and(|v| v == "true")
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
    let db_url =
        env_non_empty("DATABASE_URL").expect("FATAL: DATABASE_URL must be set (fail-closed)");
    let db = NodeDb::connect(&db_url, 12)
        .await
        .expect("FATAL: failed to connect to PostgreSQL");
    db.migrate()
        .await
        .expect("FATAL: PostgreSQL migration failed");
    info!("PostgreSQL connected & migrated");

    let session_secret = env_non_empty("SESSION_SECRET")
        .unwrap_or_else(|| {
            warn!("SESSION_SECRET not set; generating ephemeral key");
            random_hex(32)
        })
        .into_bytes();

    // Secret provider: credential values live here, never in the database
    // (CONTRACTS.md C13). Fail closed if the directory is unusable or a
    // legacy sealed value cannot be moved and verified.
    let secret_dir =
        env_non_empty("SECRET_DIR").unwrap_or_else(|| match env_non_empty("DATA_DIR") {
            Some(data) => format!("{data}/secrets"),
            None => "secrets".to_string(),
        });
    let secret_provider = std::sync::Arc::new(
        secrets::FileSecretProvider::new(&secret_dir)
            .unwrap_or_else(|e| panic!("FATAL: secret provider unavailable (fail-closed): {e}")),
    );
    migrate_legacy_secrets(&db, &secret_provider, &session_secret)
        .await
        .unwrap_or_else(|e| panic!("FATAL: legacy secret migration failed (fail-closed): {e}"));

    // Refuse startup with zero/fake factory addresses unless ALLOW_DEV_DEFAULTS=true.
    let allow_dev = env_bool_true("ALLOW_DEV_DEFAULTS");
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
            factories.insert(
                chain_id,
                parse_address("0x1000000000000000000000000000000000000001").unwrap(),
            );
        }
    }
    assert!(
        !factories.is_empty(),
        "FATAL: configure at least one real SweepFactory address (BASE_FACTORY, BSC_FACTORY, BASE_SEPOLIA_FACTORY, or BSC_TESTNET_FACTORY)"
    );

    let init_code_hash = load_init_code_hash_strict(env_non_empty("INIT_CODE_HASH"))
        .unwrap_or_else(|e| panic!("FATAL: {e}"));

    let chain_rpcs = watcher::load_chain_rpcs();
    let preflight_http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .expect("preflight http client");
    let mut chain_integrity = HashMap::new();
    let bsc_testnet_usdt = env_non_empty("BSC_TESTNET_USDT");
    for (&chain_id, factory) in &factories {
        if allow_dev {
            // Dev mode MUST NEVER report an on-chain verification as production-proven.
            chain_integrity.insert(chain_id, dev_mode_integrity_status(chain_id));
            continue;
        }
        let (exp_tok, exp_dec) = expected_token_decimals(chain_id, bsc_testnet_usdt.as_deref());
        if let Some(rpc_cfg) = chain_rpcs.get(&chain_id) {
            let fac_hex = format_eip55(factory);
            match verify_chain_factory_on_rpc(
                &preflight_http,
                &rpc_cfg.rpc_urls,
                chain_id,
                &fac_hex,
                &init_code_hash,
                exp_tok,
                exp_dec,
            )
            .await
            {
                Ok(()) => {
                    chain_integrity.insert(
                        chain_id,
                        ChainIntegrityStatus {
                            chain_id,
                            verified: true,
                            error: None,
                        },
                    );
                }
                Err(e) => {
                    // Degrade only this chain rather than panicking the entire node on a transient RPC outage.
                    warn!(chain_id, error = %e, "chain integrity preflight failed; chain degraded (invoices blocked)");
                    chain_integrity.insert(
                        chain_id,
                        ChainIntegrityStatus {
                            chain_id,
                            verified: false,
                            error: Some(e.to_string()),
                        },
                    );
                }
            }
        } else {
            chain_integrity.insert(
                chain_id,
                ChainIntegrityStatus {
                    chain_id,
                    verified: false,
                    error: Some("RPC not configured; chain integrity unproven".to_string()),
                },
            );
        }
    }

    let chain_integrity: integrity::ChainIntegrityMap =
        Arc::new(std::sync::RwLock::new(chain_integrity));
    let proof_refresh_secs: u64 = env::var("CHAIN_PROOF_REFRESH_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300)
        .clamp(30, 3600);

    // C28: runtime configuration may disable a compiled module and may
    // never enable an absent one; a bad module name fails closed here.
    let modules = sweeproute_modules::ModuleSet::resolve(
        &env_non_empty("SWEEPROUTE_DISABLED_MODULES").unwrap_or_default(),
        &env_non_empty("SWEEPROUTE_ENABLED_MODULES").unwrap_or_default(),
    )
    .unwrap_or_else(|e| {
        tracing::error!("FATAL: module configuration invalid (fail-closed): {e}");
        std::process::exit(1);
    });
    info!(modules = ?modules.enabled_names(), "enabled modules");

    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // A disabled module spawns no worker (C28). The local watcher,
    // sweeper and webhook workers do not depend on the cloud control
    // plane, so a cloud outage never stops settlement work.
    let mut worker_handles = Vec::new();
    if modules.is_enabled(sweeproute_modules::Module::Watcher) {
        worker_handles.push(tokio::spawn(watcher::run_watcher_loop(
            db.clone(),
            chain_rpcs.clone(),
            shutdown_rx.clone(),
        )));
    }
    if modules.is_enabled(sweeproute_modules::Module::Sweeper) {
        worker_handles.push(tokio::spawn(sweeper::run_sweeper_loop(
            db.clone(),
            factories.clone(),
            chain_rpcs.clone(),
            shutdown_rx.clone(),
        )));
    }
    if modules.is_enabled(sweeproute_modules::Module::Webhook) {
        worker_handles.push(tokio::spawn(webhooks::run_webhook_loop(
            db.clone(),
            secret_provider.clone(),
            shutdown_rx.clone(),
        )));
    }
    // Chain proof refresh (C27.E4): a transient RPC outage at startup
    // must not block invoices until a manual restart. Dev mode never
    // refreshes, because dev integrity must never report as proven.
    if !allow_dev {
        worker_handles.push(tokio::spawn(run_chain_proof_refresh_loop(
            preflight_http.clone(),
            Arc::clone(&chain_integrity),
            factories.clone(),
            chain_rpcs.clone(),
            init_code_hash,
            bsc_testnet_usdt.clone(),
            proof_refresh_secs,
            shutdown_rx.clone(),
        )));
    }

    let cloud = CloudFailoverClient::from_csv(
        &env_non_empty("CLOUD_CONTROL_PLANE_URLS").unwrap_or_default(),
    );

    // C29 (EXT-01): pinned cloud public key (public only). All three
    // pin variables absent = standalone, behaviour unchanged; a
    // partial or invalid pin fails startup closed.
    let signed_config = Arc::new(match signed_config::SignedConfigGate::from_env() {
        Ok(gate) => gate,
        Err(e) => {
            // Fail closed without a new panic path (quality ratchet).
            eprintln!("FATAL: signed config pin invalid (fail-closed): {e}");
            std::process::exit(1);
        }
    });
    if signed_config.is_enabled() {
        info!(
            key_id = signed_config.key_id().unwrap_or_default(),
            epoch = ?signed_config.epoch(),
            state = signed_config.state_name(signed_config::unix_now()),
            "signed config gate enabled (C29)"
        );
        // One parser for cloud endpoints: the same failover list
        // the status probe uses, never a second hand-rolled split.
        let endpoints: Vec<String> = cloud.endpoints().to_vec();
        if modules.is_enabled(sweeproute_modules::Module::ConfigSync) && !endpoints.is_empty() {
            let sync_secs: u64 = env::var("SIGNED_CONFIG_SYNC_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(300)
                .clamp(30, 3600);
            worker_handles.push(tokio::spawn(signed_config::run_sync_loop(
                Arc::clone(&signed_config),
                endpoints,
                sync_secs,
                shutdown_rx.clone(),
            )));
        } else {
            info!("signed config sync not started (config-sync off or no cloud URLs); cached policy enforced");
        }
    } else {
        info!("signed config gate disabled (standalone, no cloud pin configured)");
    }

    let state = Arc::new(NodeState {
        db,
        secrets: secret_provider,
        setup_token: env_non_empty("SETUP_TOKEN"),
        allowed_origin: env_non_empty("ALLOWED_ORIGIN"),
        session_secret,
        init_code_hash,
        factories,
        bsc_testnet_usdt,
        chain_rpcs,
        chain_integrity,
        allow_dev_defaults: allow_dev,
        cloud,
        signed_config,
        modules,
        rate_limiter: std::sync::Arc::new(std::sync::Mutex::new(
            sweeproute_core::ratelimit::RateLimiter::new(60, 60),
        )),
        sensitive_auth_rate_limiter: std::sync::Arc::new(std::sync::Mutex::new(
            sweeproute_core::ratelimit::RateLimiter::new(
                SENSITIVE_AUTH_MAX_ATTEMPTS,
                SENSITIVE_AUTH_WINDOW_SECS,
            ),
        )),
    });

    let port: u16 = env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8080);
    let bind = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .expect("bind failed");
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
    tokio::select! { () = ctrl_c => {}, () = terminate => {} }
    let _ = shutdown_tx.send(true);
    info!("graceful shutdown signal broadcast to workers");
}

/// One-time move of legacy sealed TOTP/webhook values out of the database
/// into the secret provider (CONTRACTS.md C13.E2). Each value is opened,
/// stored, read back and fingerprint-verified before its database cell is
/// wiped. Any failure aborts startup rather than serving with credential
/// values in the database or silently losing them.
async fn migrate_legacy_secrets(
    db: &NodeDb,
    provider: &secrets::FileSecretProvider,
    master_key: &[u8],
) -> Result<(), String> {
    let totp_rows = db
        .list_legacy_totp_secrets()
        .await
        .map_err(|e| e.to_string())?;
    for (user_id, sealed) in &totp_rows {
        let (reference, fingerprint) = secrets::migrate_legacy_sealed_value(
            provider,
            &format!("totp-{user_id}"),
            master_key,
            sealed,
        )?;
        db.apply_totp_secret_ref_and_wipe(*user_id, reference.as_str(), &fingerprint)
            .await
            .map_err(|e| e.to_string())?;
    }
    let webhook_rows = db
        .list_legacy_webhook_secrets()
        .await
        .map_err(|e| e.to_string())?;
    for (project_id, sealed) in &webhook_rows {
        let (reference, fingerprint) = secrets::migrate_legacy_sealed_value(
            provider,
            &format!("webhook-{project_id}"),
            master_key,
            sealed,
        )?;
        db.apply_webhook_secret_ref_and_wipe(*project_id, reference.as_str(), &fingerprint)
            .await
            .map_err(|e| e.to_string())?;
    }
    if !totp_rows.is_empty() || !webhook_rows.is_empty() {
        info!(
            totp = totp_rows.len(),
            webhook = webhook_rows.len(),
            "legacy sealed secrets moved to provider; database copies wiped"
        );
    }
    Ok(())
}

#[cfg(test)]
mod env_non_empty_tests {
    use super::env_non_empty;

    #[test]
    fn env_non_empty_trims_and_rejects_blank() {
        let key = "SWEEPROUTE_TEST_ENV_NON_EMPTY_LANEF";
        std::env::remove_var(key);
        assert_eq!(env_non_empty(key), None);
        std::env::set_var(key, "   ");
        assert_eq!(env_non_empty(key), None);
        std::env::set_var(key, "  value  ");
        assert_eq!(env_non_empty(key), Some("value".to_string()));
        std::env::remove_var(key);
    }
}

#[cfg(test)]
mod env_number_or_tests {
    use super::env_number_or;

    #[test]
    fn env_number_or_parses_or_falls_back() {
        let key = "SWEEPROUTE_TEST_ENV_NUMBER_OR_LANEF";
        std::env::remove_var(key);
        assert_eq!(env_number_or::<u64>(key, 60), 60);
        std::env::set_var(key, "not-a-number");
        assert_eq!(env_number_or::<u64>(key, 60), 60);
        std::env::set_var(key, "42");
        assert_eq!(env_number_or::<u64>(key, 60), 42);
        std::env::set_var(key, "-5");
        assert_eq!(env_number_or::<i64>(key, 900), -5);
        std::env::remove_var(key);
    }
}

#[cfg(test)]
mod env_bool_true_tests {
    use super::env_bool_true;

    #[test]
    fn env_bool_true_only_exact_true() {
        let key = "SWEEPROUTE_TEST_ENV_BOOL_TRUE_LANEF";
        std::env::remove_var(key);
        assert!(!env_bool_true(key));
        std::env::set_var(key, "true");
        assert!(env_bool_true(key));
        std::env::set_var(key, "True");
        assert!(!env_bool_true(key));
        std::env::set_var(key, " true");
        assert!(!env_bool_true(key));
        std::env::set_var(key, "1");
        assert!(!env_bool_true(key));
        std::env::set_var(key, "false");
        assert!(!env_bool_true(key));
        std::env::remove_var(key);
    }
}
