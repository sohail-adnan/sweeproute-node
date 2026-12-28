#[cfg(feature = "alerts")]
mod alerts;
mod api;
mod auth;
#[cfg(feature = "backup")]
mod backup;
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
mod ssrf;
#[cfg(feature = "sweeper")]
mod sweeper;
#[cfg(feature = "watcher")]
mod watcher;
#[cfg(feature = "webhook")]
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

#[cfg(feature = "file-logs")]
use tracing_subscriber::prelude::*;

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

/// Fail-closed startup exit without a new panic path (quality ratchet).
fn fatal(message: String) -> ! {
    eprintln!("FATAL: {message}");
    std::process::exit(1);
}

/// Secret canary check for log files: ensure no secret references in logs (C13/C22).
/// Logs must never contain plaintext secret values, secret:// references, or sensitive data.
#[cfg(feature = "file-logs")]
fn log_secret_canary_check(log_dir: &str) -> Result<(), String> {
    use std::fs;
    
    // Patterns that indicate secrets in logs (C13/C22):
    // - secret:// references
    // - Plaintext API keys/keys (common prefixes)
    // - Base64 strings that look like keys
    let sensitive_patterns = [
        "secret://",
        "SECRET_=",
        "DATABASE_URL=",
        "password=",
        "api_key=",
        "apikey=",
        "private_key=",
        "privatekey=",
        "bearer=",
        "token=",
        "auth_token=",
        "access_token=",
        "refresh_token=",
    ];
    
    let entries = fs::read_dir(log_dir)
        .map_err(|e| format!("cannot read log directory: {e}"))?;
    
    let mut violations = Vec::new();
    
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read directory entry: {e}"))?;
        let path = entry.path();
        
        // Only check .log files
        if path.extension().and_then(|s| s.to_str()) != Some("log") {
            continue;
        }
        
        let content = fs::read_to_string(&path)
            .map_err(|e| format!("cannot read log file {}: {e}", path.display()))?;
        
        for pattern in &sensitive_patterns {
            if content.contains(pattern) {
                // Check if it's a false positive in a warning about secrets
                // (acceptable: "secrets due for rotation (names only)")
                let lines: Vec<&str> = content.lines().collect();
                for line in &lines {
                    if line.contains(pattern) {
                        // Allow certain safe patterns (warnings, descriptions)
                        let is_safe_warning = line.contains("names only") 
                            || line.contains("never")
                            || line.contains("unresolved")
                            || line.contains("reference");
                        
                        if !is_safe_warning {
                            violations.push(format!(
                                "{}: line contains '{}': {}",
                                path.file_name().and_then(|n| n.to_str()).unwrap_or("unknown"),
                                pattern,
                                line.trim().chars().take(80).collect::<String>()
                            ));
                        }
                    }
                }
            }
        }
    }
    
    if !violations.is_empty() {
        return Err(format!(
            "found {} potential secret leak(s) in log files (C13/C22 violation):\n  - {}",
            violations.len(),
            violations.join("\n  - ")
        ));
    }
    
    Ok(())
}

#[tokio::main]
async fn main() {
    // Log initialization: stdout always; file-logs with rotation optional via feature flag.
    // Retention: LOG_MAX_SIZE_MB (default 100), LOG_RETENTION_DAYS (default 30).
    // Secret canary: logs scanned for secret references on startup (C13/C22).
    let _log_max_size_mb: u64 = env_number_or("LOG_MAX_SIZE_MB", 100u64);
    let _log_retention_days: u64 = env_number_or("LOG_RETENTION_DAYS", 30u64);
    
    #[cfg(feature = "file-logs")]
    let log_dir = env_non_empty("LOG_DIR")
        .unwrap_or_else(|| "./logs".to_string());
    
    #[cfg(feature = "file-logs")]
    {
        // Ensure log directory exists with secure permissions
        std::fs::create_dir_all(&log_dir).unwrap_or_else(|e| {
            fatal(format!("failed to create log directory (fail-closed): {e}"))
        });
        
        // Set secure permissions on log directory (owner-only)
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o700);
            std::fs::set_permissions(&log_dir, perms).unwrap_or_else(|e| {
                fatal(format!("failed to set log directory permissions (fail-closed): {e}"))
            });
        }
        
        let file_appender = tracing_appender::rolling::Builder::new()
            .rotation(tracing_appender::rolling::Rotation::DAILY)
            .filename_prefix("sweeproute")
            .filename_suffix(".log")
            .max_log_files(_log_retention_days as usize)
            .build(&log_dir)
            .unwrap_or_else(|e| fatal(format!("failed to create log appender (fail-closed): {e}")));
        
        let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);
        
        // Dual-layer subscriber: stdout + file with same filtering
        let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| "sweeproute_node=info,tower_http=info".into());
        
        tracing_subscriber::registry()
            .with(env_filter.clone())
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(std::io::stdout)
            )
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(non_blocking)
                    .with_ansi(false)
            )
            .init();
    }
    
    #[cfg(not(feature = "file-logs"))]
    {
        tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| "sweeproute_node=info,tower_http=info".into()),
            )
            .init();
    }

    // Secret manager first: every credential below may be a
    // secret:// reference resolved through the encrypted provider
    // (docs/SECRET-MANAGER.md). No master key fails closed.
    let secret_provider = std::sync::Arc::new(
        secrets::FileSecretProvider::from_env()
            .unwrap_or_else(|e| fatal(format!("secret provider unavailable (fail-closed): {e}"))),
    );
    
    // Secret canary for log files: scan existing logs for secret references (C13/C22).
    // Logs must never contain plaintext secret values.
    #[cfg(feature = "file-logs")]
    {
        if let Err(e) = log_secret_canary_check(&log_dir) {
            fatal(format!("log secret canary check failed (fail-closed): {e}"));
        }
    }
    // Operator secret tools (never print values):
    //   sweeproute-node secret-backup <archive-path>
    //   sweeproute-node secret-restore <archive-path>
    // Passphrase comes from SECRET_BACKUP_PASSPHRASE_FILE only. Tools
    // run before plaintext migration so a bad entry is isolated and
    // reported by the tool instead of blocking backup/restore.
    let args: Vec<String> = env::args().collect();
    if args.len() == 3 && (args[1] == "secret-backup" || args[1] == "secret-restore") {
        std::process::exit(run_secret_tool(&secret_provider, &args[1], &args[2]));
    }
    if args.len() > 1 {
        fatal(format!("unknown argument: {}", args[1]));
    }

    match secret_provider.migrate_plaintext_files() {
        Ok(0) => {}
        Ok(count) => info!(count, "legacy plaintext secret files re-encrypted"),
        Err(e) => fatal(format!("secret file migration failed (fail-closed): {e}")),
    }
    secret_provider
        .canary()
        .unwrap_or_else(|e| fatal(format!("secret provider canary failed (fail-closed): {e}")));

    // Rotation-due warning (names only): values older than
    // SECRET_ROTATION_MAX_AGE_DAYS (default 90) or expired.
    let max_age_days: u64 = env_number_or("SECRET_ROTATION_MAX_AGE_DAYS", 90u64);
    let due = secret_provider.rotation_due(secrets::now_unix(), max_age_days * 86_400);
    if !due.due.is_empty() || !due.failed.is_empty() {
        warn!(
            due = ?due.due,
            unreadable = ?due.failed,
            "secrets due for rotation or unreadable (names only)"
        );
    }

    // Fail closed if DATABASE_URL (or DATABASE_URL_REF) is missing,
    // unresolvable, or unreachable. The value is never logged.
    let db_url = secrets::env_secret(secret_provider.as_ref(), "DATABASE_URL")
        .unwrap_or_else(|e| {
            fatal(format!(
                "DATABASE_URL reference unresolved (fail-closed): {e}"
            ))
        })
        .expect("FATAL: DATABASE_URL must be set (fail-closed)");
    let db = NodeDb::connect(secrecy::ExposeSecret::expose_secret(&db_url), 12)
        .await
        .expect("FATAL: failed to connect to PostgreSQL");
    db.migrate()
        .await
        .expect("FATAL: PostgreSQL migration failed");
    info!("PostgreSQL connected & migrated");

    let session_secret = match secrets::env_secret(secret_provider.as_ref(), "SESSION_SECRET") {
        Ok(Some(value)) => secrecy::ExposeSecret::expose_secret(&value)
            .as_bytes()
            .to_vec(),
        Ok(None) => {
            warn!("SESSION_SECRET not set; generating ephemeral key");
            random_hex(32).into_bytes()
        }
        Err(e) => fatal(format!(
            "SESSION_SECRET reference unresolved (fail-closed): {e}"
        )),
    };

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

    let chain_rpcs = rpc::load_chain_rpcs();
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
    let proof_refresh_secs: u64 = env_number_or("CHAIN_PROOF_REFRESH_SECS", 300).clamp(30, 3600);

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
    #[cfg(feature = "watcher")]
    if modules.is_enabled(sweeproute_modules::Module::Watcher) {
        worker_handles.push(tokio::spawn(watcher::run_watcher_loop(
            db.clone(),
            chain_rpcs.clone(),
            shutdown_rx.clone(),
        )));
    }
    #[cfg(feature = "sweeper")]
    if modules.is_enabled(sweeproute_modules::Module::Sweeper) {
        worker_handles.push(tokio::spawn(sweeper::run_sweeper_loop(
            db.clone(),
            factories.clone(),
            chain_rpcs.clone(),
            shutdown_rx.clone(),
        )));
    }
    #[cfg(feature = "webhook")]
    if modules.is_enabled(sweeproute_modules::Module::Webhook) {
        worker_handles.push(tokio::spawn(webhooks::run_webhook_loop(
            db.clone(),
            secret_provider.clone(),
            shutdown_rx.clone(),
        )));
    }
    #[cfg(feature = "backup")]
    if modules.is_enabled(sweeproute_modules::Module::Backup) {
        worker_handles.push(tokio::spawn(backup::run_backup_loop(shutdown_rx.clone())));
    }
    #[cfg(feature = "alerts")]
    if modules.is_enabled(sweeproute_modules::Module::Alerts) {
        worker_handles.push(tokio::spawn(alerts::run_alerts_loop(
            Arc::clone(&chain_integrity),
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
    let signed_config = Arc::new(
        match signed_config::SignedConfigGate::from_env(
            &secret_provider,
            modules.is_enabled(sweeproute_modules::Module::ConfigSync)
                && !cloud.endpoints().is_empty(),
        ) {
            Ok(gate) => gate,
            Err(e) => {
                // Fail closed without a new panic path (quality ratchet).
                eprintln!("FATAL: signed config pin invalid (fail-closed): {e}");
                std::process::exit(1);
            }
        },
    );
    // C30: platform collector targets from pinned factories plus
    // PLATFORM_COLLECTOR_<chainId> pins; invalid pin fails closed.
    if signed_config.is_enabled() {
        if let Err(e) = signed_config.init_collector_from_env(&factories) {
            eprintln!("FATAL: platform collector configuration invalid (fail-closed): {e}");
            std::process::exit(1);
        }
    }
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
            let sync_secs: u64 = env_number_or("SIGNED_CONFIG_SYNC_SECS", 300).clamp(30, 3600);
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
        setup_token: env_non_empty("SETUP_TOKEN_REF").or_else(|| env_non_empty("SETUP_TOKEN")),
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

    let port: u16 = env_number_or("PORT", 8080);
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

#[cfg(test)]
#[cfg(feature = "file-logs")]
mod log_secret_canary_tests {
    use super::log_secret_canary_check;
    use std::fs;

    #[test]
    fn log_secret_canary_passes_clean_logs() {
        let temp_dir = tempfile::tempdir().unwrap();
        let log_file = temp_dir.path().join("test.log");
        
        // Write clean log content
        fs::write(&log_file, "INFO: application started\nDEBUG: processing request\n").unwrap();
        
        // Should pass canary check
        let result = log_secret_canary_check(temp_dir.path().to_str().unwrap());
        assert!(result.is_ok(), "clean logs should pass canary check: {:?}", result);
    }

    #[test]
    fn log_secret_canary_detects_secret_leaks() {
        let temp_dir = tempfile::tempdir().unwrap();
        let log_file = temp_dir.path().join("test.log");
        
        // Write log with secret leak
        fs::write(&log_file, "INFO: SECRET_KEY=abc123def456\n").unwrap();
        
        // Should fail canary check
        let result = log_secret_canary_check(temp_dir.path().to_str().unwrap());
        assert!(result.is_err(), "logs with secret leaks should fail canary check");
        assert!(result.unwrap_err().contains("SECRET_KEY="));
    }

    #[test]
    fn log_secret_canary_allows_safe_warnings() {
        let temp_dir = tempfile::tempdir().unwrap();
        let log_file = temp_dir.path().join("test.log");
        
        // Write safe warning about secrets (names only)
        fs::write(
            &log_file,
            "WARN: secrets due for rotation (names only): api_key, webhook_secret\n"
        ).unwrap();
        
        // Should pass canary check
        let result = log_secret_canary_check(temp_dir.path().to_str().unwrap());
        assert!(result.is_ok(), "safe warnings should pass canary check");
    }

    #[test]
    fn log_secret_canary_detects_secret_url_references() {
        let temp_dir = tempfile::tempdir().unwrap();
        let log_file = temp_dir.path().join("test.log");
        
        // Write log with secret:// reference
        fs::write(&log_file, "ERROR: secret://file/database-url\n").unwrap();
        
        // Should fail canary check (not a safe warning)
        let result = log_secret_canary_check(temp_dir.path().to_str().unwrap());
        assert!(result.is_err(), "logs with secret:// references should fail canary check");
    }

    #[test]
    fn log_secret_canary_allows_unresolved_warnings() {
        let temp_dir = tempfile::tempdir().unwrap();
        let log_file = temp_dir.path().join("test.log");
        
        // Write safe warning about unresolved secret
        fs::write(
            &log_file,
            "WARN: secret reference unresolved; chain disabled (fail-closed)\n"
        ).unwrap();
        
        // Should pass canary check
        let result = log_secret_canary_check(temp_dir.path().to_str().unwrap());
        assert!(result.is_ok(), "unresolved warnings should pass canary check");
    }

    #[test]
    fn log_secret_canary_ignores_non_log_files() {
        let temp_dir = tempfile::tempdir().unwrap();
        
        // Create non-log files
        fs::write(temp_dir.path().join("not-a-log"), "SECRET=bad\n").unwrap();
        fs::write(temp_dir.path().join("data.txt"), "SECRET_KEY=value\n").unwrap();
        
        // Should pass canary check (non-log files ignored)
        let result = log_secret_canary_check(temp_dir.path().to_str().unwrap());
        assert!(result.is_ok(), "non-log files should be ignored");
    }

    #[test]
    fn log_secret_canary_detects_multiple_patterns() {
        let temp_dir = tempfile::tempdir().unwrap();
        let log_file = temp_dir.path().join("test.log");
        
        // Write log with multiple secret patterns
        fs::write(
            &log_file,
            "INFO: api_key=secret123\nWARN: password=pass456\nDEBUG: token=abc\n"
        ).unwrap();
        
        // Should fail canary check
        let result = log_secret_canary_check(temp_dir.path().to_str().unwrap());
        assert!(result.is_err(), "logs with multiple secret patterns should fail canary check");
    }
}

/// Encrypted secret backup/restore tool. Returns a process exit code;
/// bad entries are isolated and named, values are never printed.
fn run_secret_tool(provider: &secrets::FileSecretProvider, command: &str, path: &str) -> i32 {
    use std::io::Write;
    let passphrase = match secrets::backup_passphrase_from_env() {
        Ok(passphrase) => passphrase,
        Err(e) => {
            eprintln!("FATAL: {e}");
            return 1;
        }
    };
    if command == "secret-backup" {
        match provider.export_encrypted_backup(&passphrase) {
            Ok(backup) => {
                let mut opts = std::fs::OpenOptions::new();
                opts.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                let written = opts
                    .open(path)
                    .and_then(|mut f| f.write_all(&backup.archive).and_then(|()| f.sync_all()));
                if written.is_ok() {
                    println!(
                        "secret backup written (isolated bad entries: {})",
                        backup.failed.join(",")
                    );
                    i32::from(!backup.failed.is_empty())
                } else {
                    eprintln!("FATAL: cannot write backup archive (refusing to overwrite)");
                    1
                }
            }
            Err(e) => {
                eprintln!("FATAL: {e}");
                1
            }
        }
    } else {
        let archive = std::fs::symlink_metadata(path)
            .ok()
            .filter(|m| m.is_file() && !m.file_type().is_symlink())
            .and_then(|_| std::fs::read(path).ok());
        if let Some(bytes) = archive {
            match provider.import_encrypted_backup(&bytes, &passphrase) {
                Ok(outcome) => {
                    println!(
                        "secret restore imported {} (isolated bad entries: {})",
                        outcome.imported,
                        outcome.failed.join(",")
                    );
                    i32::from(!outcome.failed.is_empty())
                }
                Err(e) => {
                    eprintln!("FATAL: {e}");
                    1
                }
            }
        } else {
            eprintln!("FATAL: backup archive unreadable or symlinked (fail-closed)");
            1
        }
    }
}
