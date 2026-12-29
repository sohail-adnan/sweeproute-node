// SweepRoute node binary entry point. Module wiring is feature-gated;
// see Cargo.toml for the feature map and docs/LIBRARY-UTILIZATION.md.
#[cfg(feature = "secret-backup-age")]
mod age_backup;
#[cfg(feature = "alerts")]
mod alerts;
#[cfg(feature = "analytics")]
mod analytics;
mod api;
mod auth;
#[cfg(feature = "backup")]
mod backup;
#[cfg(feature = "cache")]
mod cache;
#[cfg(feature = "card-onramp")]
mod card_onramp;
#[cfg(feature = "chains-alloy")]
mod chains_alloy;
#[cfg(feature = "chains-bitcoin")]
mod chains_bitcoin;
#[cfg(feature = "chains-solana")]
mod chains_solana;
#[cfg(feature = "chains-tron")]
mod chains_tron;
#[cfg(feature = "checkout-hosted")]
mod checkout_hosted;
#[cfg(feature = "checkout")]
mod checkout_link;
#[cfg(feature = "checkout-partial")]
mod checkout_partial;
#[cfg(feature = "checkout-popup")]
mod checkout_popup;
mod cloud;
mod config;
pub mod db;
#[cfg(feature = "email-outbox")]
mod email_outbox;
#[cfg(feature = "fiat")]
mod emvco_rails;
#[cfg(feature = "escrow")]
mod escrow;
#[cfg(feature = "fiat")]
mod exchange_conversion;
#[cfg(feature = "export")]
mod export;
#[cfg(feature = "fiat")]
mod fiat;
#[cfg(feature = "payouts")]
mod foundation_payouts;
#[cfg(feature = "fiat")]
mod fx_quotes;
mod health;
mod integrity;
#[cfg(feature = "jobs")]
mod jobs;
#[cfg(feature = "log-rotation")]
mod log_rotation;
#[cfg(feature = "mcp")]
mod mcp_server;
#[cfg(feature = "observability")]
mod observability;
#[cfg(feature = "onboarding")]
mod onboarding;
#[cfg(feature = "onboarding-referral")]
mod onboarding_referral;
#[cfg(feature = "secret-openbao")]
mod openbao;
#[cfg(feature = "invoice")]
mod qr;
#[cfg(feature = "ratelimit")]
mod ratelimit;
mod rbac;
#[cfg(feature = "remote-patch")]
mod remote_patch;
mod rpc;
#[cfg(feature = "search")]
mod search;
mod secrets;
#[cfg(feature = "fiat")]
mod sepa_rail;
#[cfg(feature = "shopify")]
mod shopify;
mod signed_config;
#[cfg(feature = "smart-bridge")]
mod smart_bridge;
mod ssrf;
#[cfg(feature = "sweeper")]
mod sweeper;
#[cfg(feature = "tls-acme")]
mod tls_acme;
#[cfg(feature = "validation")]
mod validation;
#[cfg(feature = "wallet-registry")]
mod wallet_registry;
#[cfg(feature = "watcher")]
mod watcher;
#[cfg(feature = "webhook")]
mod webhooks;
#[cfg(feature = "x402")]
mod x402;

use std::{collections::HashMap, env, sync::Arc};

use api::{build_router, NodeState, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use auth::random_hex;
use cloud::CloudFailoverClient;
use db::NodeDb;
use integrity::{
    dev_mode_integrity_status, expected_token_decimals, load_init_code_hash_strict,
    run_chain_proof_refresh_loop, verify_chain_factory_on_rpc, ChainIntegrityStatus,
};
use sweeproute_core::evm::{format_eip55, parse_address};
use tokio::sync::watch;
use tracing::{info, warn};

// Environment settings are centralized in `config`: every
// variable is declared once there as a typed field and consumed
// through `config::settings()`. No module reads the environment
// directly (the `env_centralization_gate` test enforces this).

/// Fail-closed startup exit without a new panic path (quality ratchet).
fn fatal(message: String) -> ! {
    eprintln!("FATAL: {message}");
    std::process::exit(1);
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "sweeproute_node=info,tower_http=info".into()),
        )
        .init();

    // Typed startup configuration (Figment: env over CONFIG_FILE TOML
    // over defaults). Invalid values fail closed here. The snapshot
    // is installed first so every consumer below — observability,
    // the secret provider, every worker — reads settings from this
    // one load and nowhere else.
    let cfg = config::Config::load()
        .unwrap_or_else(|e| fatal(format!("configuration load failed (fail-closed): {e}")));
    config::init(cfg.clone());

    // Observability (default-off feature): the Sentry guard must stay
    // bound for the whole process; dropping it closes the client.
    #[cfg(feature = "observability")]
    let _observability_guard = {
        let telemetry_config = observability::TelemetryConfig::from_config(&cfg);
        let guard = observability::init_observability(&telemetry_config);
        #[cfg(feature = "telemetry-export")]
        if telemetry_config.telemetry_enabled {
            tokio::spawn(observability::collect_system_metrics(
                observability::exporters::shared_quota(),
            ));
        }
        guard
    };
    #[cfg(feature = "cache")]
    cache::init_cache();

    // Secret manager first: every credential below may be a
    // secret:// reference resolved through the ONE selected provider
    // (docs/SECRET-MANAGER.md). `provider_from_env` builds exactly the
    // provider named by SECRET_PROVIDER through
    // validate_provider_selection: an unknown or combined selection
    // fails closed, selecting OpenBao never also builds the file
    // provider, and there is no plain-value fallback provider.
    let selected_provider: secrets::SelectedSecretProvider = secrets::provider_from_env()
        .unwrap_or_else(|e| fatal(format!("secret provider unavailable (fail-closed): {e}")));
    let file_provider = selected_provider.file_provider();
    let secret_provider: std::sync::Arc<dyn secrets::SecretProvider> =
        selected_provider.trait_object();
    // Operator secret tools (never print values):
    //   sweeproute-node secret-backup <archive-path>
    //   sweeproute-node secret-restore <archive-path>
    //   sweeproute-node secret-backup-age <archive-path>   (feature)
    //   sweeproute-node secret-restore-age <archive-path>  (feature)
    // Passphrase comes from SECRET_BACKUP_PASSPHRASE_FILE only. Tools
    // run before plaintext migration so a bad entry is isolated and
    // reported by the tool instead of blocking backup/restore.
    let args: Vec<String> = env::args().collect();
    if args.len() == 3 && (args[1] == "secret-backup" || args[1] == "secret-restore") {
        // Backup/restore tools operate on encrypted secret files; when
        // another provider is selected they fail closed instead of
        // silently acting on a provider that is not live.
        let Some(file_provider) = file_provider.as_ref() else {
            fatal(
                "secret-backup/secret-restore require the encrypted-file provider to be the selected provider (fail-closed)"
                    .to_string(),
            );
        };
        std::process::exit(run_secret_tool(file_provider, &args[1], &args[2]));
    }
    // C31 config-swap proof surface: print the effective
    // configuration plan (endpoint hosts only, never full RPC URLs,
    // which may embed keys) and exit before any database work.
    if args.len() == 2 && args[1] == "config-plan" {
        let endpoints: std::collections::HashMap<u64, Vec<String>> = rpc::load_chain_rpcs()
            .into_iter()
            .map(|(chain_id, chain)| (chain_id, chain.rpc_urls))
            .collect();
        let plan = cfg.effective_plan(&endpoints);
        match serde_json::to_string_pretty(&plan) {
            Ok(text) => println!("{text}"),
            Err(e) => fatal(format!("config plan render failed: {e}")),
        }
        std::process::exit(0);
    }
    // Age envelope tools exist only in secret-backup-age builds; in
    // other builds the commands fall through to unknown-argument
    // failure, so runtime config can never enable an absent module.
    #[cfg(feature = "secret-backup-age")]
    if args.len() == 3 && (args[1] == "secret-backup-age" || args[1] == "secret-restore-age") {
        let Some(file_provider) = file_provider.as_ref() else {
            fatal(
                "secret-backup-age/secret-restore-age require the encrypted-file provider to be the selected provider (fail-closed)"
                    .to_string(),
            );
        };
        std::process::exit(run_age_secret_tool(file_provider, &args[1], &args[2]));
    }
    if args.len() > 1 {
        fatal(format!("unknown argument: {}", args[1]));
    }

    // File-only startup maintenance runs only when the file provider
    // is the selected provider. Other providers get the trait-level
    // canary below; there is no second writable provider to migrate.
    if let Some(file_provider) = file_provider.as_ref() {
        match file_provider.migrate_plaintext_files() {
            Ok(0) => {}
            Ok(count) => info!(count, "legacy plaintext secret files re-encrypted"),
            Err(e) => fatal(format!("secret file migration failed (fail-closed): {e}")),
        }
        file_provider
            .canary()
            .unwrap_or_else(|e| fatal(format!("secret provider canary failed (fail-closed): {e}")));

        // Rotation-due warning (names only): values older than
        // SECRET_ROTATION_MAX_AGE_DAYS (default 90) or expired.
        let max_age_days = cfg.secret_rotation_max_age_days;
        let due = file_provider.rotation_due(secrets::now_unix(), max_age_days * 86_400);
        if !due.due.is_empty() || !due.failed.is_empty() {
            warn!(
                due = ?due.due,
                unreadable = ?due.failed,
                "secrets due for rotation or unreadable (names only)"
            );
        }
    } else {
        secrets::provider_canary(secret_provider.as_ref())
            .unwrap_or_else(|e| fatal(format!("secret provider canary failed (fail-closed): {e}")));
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
    // C31: resolution lives in the central config; a configured
    // mainnet factory is refused outright while MAINNET_ENABLED is
    // not true (fail-closed).
    let allow_dev = cfg.allow_dev_defaults;
    let mut factories = cfg
        .resolve_factories()
        .unwrap_or_else(|e| fatal(format!("FATAL: {e}")));
    if allow_dev && cfg.base_sepolia_factory.is_none() {
        factories.insert(
            84532,
            parse_address("0x1000000000000000000000000000000000000001").unwrap(),
        );
    }
    assert!(
        !factories.is_empty(),
        "FATAL: configure at least one real SweepFactory address (BASE_FACTORY, BSC_FACTORY, BASE_SEPOLIA_FACTORY, or BSC_TESTNET_FACTORY)"
    );

    let init_code_hash = load_init_code_hash_strict(cfg.init_code_hash.clone())
        .unwrap_or_else(|e| panic!("FATAL: {e}"));

    let chain_rpcs = rpc::load_chain_rpcs();
    let preflight_http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .expect("preflight http client");
    let mut chain_integrity = HashMap::new();
    // C32: chain 97 always preflights against the one pinned
    // testnet token (the validated deployment field, else the
    // sweeproute-core pin), never against an unpinned token.
    let bsc_testnet_usdt = Some(cfg.bsc_testnet_token());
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
    let proof_refresh_secs = cfg.chain_proof_refresh_secs;

    // C28: runtime configuration may disable a compiled module and may
    // never enable an absent one; a bad module name fails closed here.
    let modules = sweeproute_modules::ModuleSet::resolve(
        &cfg.sweeproute_disabled_modules,
        &cfg.sweeproute_enabled_modules,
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
    #[cfg(feature = "jobs")]
    if modules.is_enabled(sweeproute_modules::Module::Jobs) {
        // Email outbox (feature `email-outbox`): resolve the ONE
        // provider from its secret:// reference before the jobs
        // worker starts. The credential value is never logged;
        // a resolution failure logs the error category only and
        // leaves the sender uninstalled, so email jobs fail
        // honestly instead of pretending to send.
        #[cfg(feature = "email-outbox")]
        match email_outbox::EmailSender::from_settings(&*secret_provider) {
            Ok(Some(sender)) => {
                email_outbox::install(std::sync::Arc::new(sender));
                info!("email outbox: provider configured");
            }
            Ok(None) => {
                info!("email outbox: no provider configured; email jobs will fail until one is");
            }
            Err(error) => {
                tracing::error!(error = %error, "email outbox: provider configuration failed");
            }
        }
        worker_handles.push(tokio::spawn(jobs::run_jobs_loop(
            db.clone(),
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

    let cloud =
        CloudFailoverClient::from_csv(cfg.cloud_control_plane_urls.as_deref().unwrap_or_default());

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
    if signed_config.is_enabled()
        && let Err(e) = signed_config.init_collector_from_env(&factories)
    {
        eprintln!("FATAL: platform collector configuration invalid (fail-closed): {e}");
        std::process::exit(1);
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
            let sync_secs = cfg.signed_config_sync_secs;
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

    #[cfg(feature = "fiat")]
    let fiat_webhook_secret = cfg
        .fiat_webhook_secret_ref
        .clone()
        .and_then(|raw| secrets::SecretRef::parse(&raw).ok())
        .and_then(|reference| secrets::SecretProvider::get(&*secret_provider, &reference).ok())
        .map(|value| secrecy::ExposeSecret::expose_secret(&value).to_string());
    #[cfg(feature = "shopify")]
    let shopify_app = match (
        cfg.shopify_client_id.clone(),
        cfg.shopify_client_secret_ref.clone(),
        cfg.shopify_redirect_uri.clone(),
    ) {
        (Some(client_id), Some(client_secret_ref), Some(redirect_uri)) => {
            let scopes = cfg
                .shopify_scopes
                .as_deref()
                .map(|raw| {
                    raw.split(',')
                        .map(str::trim)
                        .filter(|scope| !scope.is_empty())
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .filter(|scopes| !scopes.is_empty())
                .unwrap_or_else(|| vec!["read_orders".to_string()]);
            Some(api::ShopifyAppConfig {
                client_id,
                client_secret_ref,
                redirect_uri,
                scopes,
                api_base_url: cfg.shopify_api_base_url.clone(),
            })
        }
        _ => None,
    };
    let state = Arc::new(NodeState {
        db,
        secrets: secret_provider,
        setup_token: cfg
            .setup_token_ref
            .clone()
            .or_else(config::legacy_setup_token),
        allowed_origin: cfg.allowed_origin.clone(),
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
        #[cfg(feature = "remote-patch")]
        remote_patch: std::sync::Arc::new(std::sync::Mutex::new(
            remote_patch::PatchBook::from_public_key_hex(
                cfg.sweeproute_remote_patch_pubkey_hex
                    .as_deref()
                    .unwrap_or_default(),
            ),
        )),
        #[cfg(feature = "card-onramp")]
        card_onramp: std::sync::Arc::new(std::sync::Mutex::new(card_onramp::OnrampStore::new())),
        #[cfg(feature = "fiat")]
        fiat: std::sync::Arc::new(std::sync::Mutex::new(fiat::FiatRouteState::new(
            fiat_webhook_secret,
        ))),
        #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
        wallet_registry: std::sync::Arc::new(std::sync::Mutex::new(
            wallet_registry::WalletRegistry::new(),
        )),
        #[cfg(feature = "shopify")]
        shopify: shopify_app,
    });

    let port = cfg.port;
    let bind = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .expect("bind failed");
    info!(%bind, "sweeproute-node listening (hardened, fail-closed)");

    // tower-governor's PeerIpKeyExtractor needs the peer SocketAddr, which
    // axum only injects with connect info (docs.rs tower_governor 0.8.0).
    #[cfg(feature = "ratelimit")]
    axum::serve(
        listener,
        build_router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal(shutdown_tx))
    .await
    .expect("server error");
    #[cfg(not(feature = "ratelimit"))]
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

/// Age-envelope secret backup/restore tool (feature
/// `secret-backup-age`, default off). Wraps the same passphrase-sealed
/// archive as `run_secret_tool` in an age X25519 envelope; restore
/// needs both the passphrase file and the age identity file. Values
/// are never printed; the manifest line carries ciphertext hash only.
#[cfg(feature = "secret-backup-age")]
fn run_age_secret_tool(provider: &secrets::FileSecretProvider, command: &str, path: &str) -> i32 {
    let passphrase = match secrets::backup_passphrase_from_env() {
        Ok(passphrase) => passphrase,
        Err(e) => {
            eprintln!("FATAL: {e}");
            return 1;
        }
    };
    if command == "secret-backup-age" {
        let recipient = match age_backup::recipient_from_env() {
            Ok(recipient) => recipient,
            Err(e) => {
                eprintln!("FATAL: {e}");
                return 1;
            }
        };
        match provider.export_encrypted_backup(&passphrase) {
            Ok(backup) => {
                let archive = zeroize::Zeroizing::new(backup.archive);
                let sealed =
                    age_backup::encrypt_backup(&archive, &recipient).and_then(|ciphertext| {
                        age_backup::write_encrypted_backup(std::path::Path::new(path), &ciphertext)
                            .map(|()| ciphertext)
                    });
                match sealed {
                    Ok(ciphertext) => {
                        let manifest = age_backup::BackupManifest::new(
                            env!("CARGO_PKG_VERSION"),
                            archive.len(),
                            &ciphertext,
                        );
                        println!(
                            "age secret backup written (created: {}, node: {}, bytes: {}, ciphertext sha256: {}, isolated bad entries: {})",
                            manifest.created_at,
                            manifest.node_version,
                            manifest.byte_count,
                            manifest.ciphertext_sha256,
                            backup.failed.join(",")
                        );
                        i32::from(!backup.failed.is_empty())
                    }
                    Err(e) => {
                        eprintln!("FATAL: {e}");
                        1
                    }
                }
            }
            Err(e) => {
                eprintln!("FATAL: {e}");
                1
            }
        }
    } else {
        let identity = match age_backup::identity_from_env_file() {
            Ok(identity) => identity,
            Err(e) => {
                eprintln!("FATAL: {e}");
                return 1;
            }
        };
        let archive = age_backup::read_encrypted_backup(std::path::Path::new(path))
            .and_then(|ciphertext| age_backup::decrypt_backup(&ciphertext, &identity));
        match archive {
            Ok(archive) => match provider.import_encrypted_backup(&archive, &passphrase) {
                Ok(outcome) => {
                    println!(
                        "age secret restore imported {} (isolated bad entries: {})",
                        outcome.imported,
                        outcome.failed.join(",")
                    );
                    i32::from(!outcome.failed.is_empty())
                }
                Err(e) => {
                    eprintln!("FATAL: {e}");
                    1
                }
            },
            Err(e) => {
                eprintln!("FATAL: {e}");
                1
            }
        }
    }
}
