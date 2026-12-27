//! EXT-01 / C29 signed-config adapter: wire JSON, file cache, pin
//! loading and cloud sync around the pure policy in
//! `sweeproute_core::signedconfig`. Verification, licence states,
//! revocation modes and fee policy stay in core; this module only
//! owns IO, environment parsing and the background loop.
//!
//! The node holds no signing key, in production or in tests: the
//! zero-signing-keys gate scans all of `src/`, so the tests use
//! pre-signed fixture configs against a fixed test public key.

mod collector;

#[cfg(test)]
mod tests;

pub use collector::ensure_sweep_claimable;
pub use sweeproute_core::signedconfig::wire::{WireCollectorChange, WireConfig};

use std::{
    env,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use sweeproute_core::signedconfig::may_settle_existing as core_may_settle_existing;
use sweeproute_core::signedconfig::{
    lock_fee_terms, may_create_invoice as core_may_create_invoice, CachedConfig, ConfigError,
    LicenceState, LockedFeeTerms,
};
use tracing::{info, warn};

use crate::secrets::{FileSecretProvider, SecretProvider, SecretRef};

/// Largest signed-config sync body the node will buffer.
const MAX_SYNC_BODY_BYTES: usize = 256 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedFile {
    config: WireConfig,
    last_trusted_time: u64,
}

struct PinConfig {
    operator_id: String,
    key_id: String,
    public_key: [u8; 32],
}

/// Cloud operator key with the `config-read` scope (shadow
/// `GET /operator/config`). The value lives only in the node secret
/// manager; configuration carries the `secret://file/<name>`
/// reference, never the plaintext key. Fetched per sync, so
/// replacing the secret file under the same key id needs no restart;
/// a new key id is an environment change and needs a restart.
pub struct OperatorKeyAuth {
    key_id: String,
    secret_ref: SecretRef,
    provider: Arc<FileSecretProvider>,
}

impl OperatorKeyAuth {
    #[must_use]
    pub fn new(key_id: String, secret_ref: SecretRef, provider: Arc<FileSecretProvider>) -> Self {
        Self {
            key_id,
            secret_ref,
            provider,
        }
    }

    fn bearer_secret(&self) -> Result<SecretString, String> {
        let value = self.provider.get(&self.secret_ref)?;
        let secret = value.expose_secret().trim();
        // Shadow operator keys are hex material of at least 32 bytes;
        // reject anything else here, naming the reference only.
        let decoded = hex::decode(secret).map_err(|_| {
            format!(
                "secret {} is not a valid operator key (fail-closed)",
                self.secret_ref.as_str()
            )
        })?;
        if decoded.len() < 32 {
            return Err(format!(
                "secret {} is not a valid operator key (fail-closed)",
                self.secret_ref.as_str()
            ));
        }
        Ok(SecretString::from(secret.to_string()))
    }
}

/// All mutable gate state behind one lock. Three separate locks
/// were taken in different orders by apply and by the invoice gate,
/// which can deadlock; one lock removes that class entirely.
struct GateState {
    cache: CachedConfig,
    collector: Option<collector::CollectorGate>,
    last_wire: Option<WireConfig>,
    last_persisted_trusted: u64,
}

struct GateInner {
    operator_id: String,
    key_id: String,
    public_key: [u8; 32],
    cache_path: PathBuf,
    operator_key: Option<OperatorKeyAuth>,
    state: Mutex<GateState>,
}

impl GateInner {
    fn load_cached(&self) {
        let bytes = match std::fs::read(&self.cache_path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                warn!(
                    path = %self.cache_path.display(),
                    error = %e,
                    "signed config cache unreadable; starting with no licence (fail closed)"
                );
                return;
            }
        };
        let file: PersistedFile = match serde_json::from_slice(&bytes) {
            Ok(file) => file,
            Err(e) => {
                warn!(
                    path = %self.cache_path.display(),
                    error = %e,
                    "signed config cache corrupt; ignored (fail closed)"
                );
                return;
            }
        };
        let (cfg, sig) = match file.config.decode() {
            Ok(parts) => parts,
            Err(e) => {
                warn!(
                    path = %self.cache_path.display(),
                    error = %e,
                    "signed config cache invalid; ignored (fail closed)"
                );
                return;
            }
        };
        let pin = |id: &str| (id == self.key_id).then_some(self.public_key);
        let mut state = match self.state.lock() {
            Ok(state) => state,
            Err(e) => {
                warn!(
                    path = %self.cache_path.display(),
                    error = %e,
                    "signed config cache lock poisoned; ignored (fail closed)"
                );
                return;
            }
        };
        if let Err(e) = state.cache.apply(cfg, &sig, &pin, 0) {
            warn!(
                path = %self.cache_path.display(),
                error = config_error_name(e),
                "signed config cache rejected; ignored (fail closed)"
            );
            return;
        }
        state.cache.observe_time(file.last_trusted_time);
        state.last_wire = Some(file.config);
        state.last_persisted_trusted = file.last_trusted_time;
    }
}

pub struct SignedConfigGate {
    inner: Option<GateInner>,
}

impl SignedConfigGate {
    #[must_use]
    pub fn disabled() -> Self {
        Self { inner: None }
    }

    #[cfg(test)]
    fn enabled(
        operator_id: String,
        key_id: String,
        public_key: [u8; 32],
        cache_path: PathBuf,
    ) -> Self {
        Self::enabled_with_operator_key(operator_id, key_id, public_key, cache_path, None)
    }

    fn enabled_with_operator_key(
        operator_id: String,
        key_id: String,
        public_key: [u8; 32],
        cache_path: PathBuf,
        operator_key: Option<OperatorKeyAuth>,
    ) -> Self {
        let inner = GateInner {
            operator_id: operator_id.clone(),
            key_id,
            public_key,
            state: Mutex::new(GateState {
                cache: CachedConfig::new(&operator_id),
                collector: None,
                last_wire: None,
                last_persisted_trusted: 0,
            }),
            cache_path,
            operator_key,
        };
        inner.load_cached();
        Self { inner: Some(inner) }
    }

    pub fn from_env(
        secret_provider: &Arc<FileSecretProvider>,
        sync_will_run: bool,
    ) -> Result<Self, String> {
        let pin = parse_pin_inputs(
            env::var("OPERATOR_ID").ok(),
            env::var("CLOUD_CONFIG_KEY_ID").ok(),
            env::var("CLOUD_CONFIG_PUBLIC_KEY_HEX").ok(),
        )?;
        let operator_key = parse_operator_key_inputs(
            env::var("OPERATOR_KEY_ID").ok(),
            env::var("OPERATOR_KEY_SECRET_REF").ok(),
        )?;
        let Some(pin) = pin else {
            if operator_key.is_some() {
                return Err(
                    "OPERATOR_KEY_ID/OPERATOR_KEY_SECRET_REF set without the signed config pin; set all pin variables or clear the operator key"
                        .to_string(),
                );
            }
            return Ok(Self::disabled());
        };
        // Shadow /operator/config requires a config-read operator
        // key; a pin without one can never sync, so fail startup
        // closed instead of silently enforcing a stale cache.
        // The key is required only when sync will actually run.
        // With config-sync off or no cloud URLs, cached policy is
        // enforced and settlement continues (C28.E4); a missing key
        // must never stop the whole node.
        let auth = match operator_key {
            Some((operator_key_id, secret_ref)) => {
                let auth =
                    OperatorKeyAuth::new(operator_key_id, secret_ref, Arc::clone(secret_provider));
                // Prove the secret exists and is well-formed at
                // startup when sync will run; the value itself is
                // never logged. With sync off or no cloud URLs a
                // missing/broken secret must not stop the node:
                // cached policy and settlement keep running (C28.E4).
                if sync_will_run {
                    auth.bearer_secret()?;
                }
                Some(auth)
            }
            None if sync_will_run => {
                return Err(
                    "signed config pin set without OPERATOR_KEY_ID and OPERATOR_KEY_SECRET_REF (secret://file/<name> in the node secret manager, config-read scope); refusing to start sync"
                        .to_string(),
                );
            }
            None => None,
        };
        let cache_path = crate::env_non_empty("SIGNED_CONFIG_CACHE_PATH")
            .map(PathBuf::from)
            .or_else(|| {
                crate::env_non_empty("DATA_DIR")
                    .map(|dir| PathBuf::from(dir).join("signed-config.json"))
            })
            .unwrap_or_else(|| PathBuf::from("signed-config.json"));
        Ok(Self::enabled_with_operator_key(
            pin.operator_id,
            pin.key_id,
            pin.public_key,
            cache_path,
            auth,
        ))
    }

    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.inner.is_some()
    }

    #[must_use]
    pub fn key_id(&self) -> Option<&str> {
        self.inner.as_ref().map(|inner| inner.key_id.as_str())
    }

    #[must_use]
    pub fn epoch(&self) -> Option<u64> {
        self.inner.as_ref().and_then(|inner| {
            inner
                .state
                .lock()
                .ok()
                .and_then(|state| state.cache.config().map(|cfg| cfg.epoch))
        })
    }

    #[must_use]
    pub fn state_name(&self, wall: u64) -> &'static str {
        match &self.inner {
            None => "disabled",
            Some(inner) => inner.state.lock().map_or("unavailable", |state| {
                licence_state_name(state.cache.state(wall))
            }),
        }
    }

    pub fn apply_wire(&self, wire: &WireConfig, now: u64) -> Result<(), String> {
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| "signed config gate is disabled".to_string())?;
        // C30: a signed collector change riding this wire is
        // verified first; rejection refuses the whole wire
        // fail-closed and the config epoch does not advance.
        if let Some(change) = &wire.collector_change {
            self.apply_collector_change(change, now)?;
        }
        let (cfg, sig) = wire.decode()?;
        let pin = |id: &str| (id == inner.key_id).then_some(inner.public_key);
        let mut state = inner
            .state
            .lock()
            .map_err(|_| "signed config cache lock poisoned".to_string())?;
        state
            .cache
            .apply(cfg, &sig, &pin, now)
            .map_err(config_error_name)?;
        state.last_wire = Some(wire.clone());
        let trusted = state.last_persisted_trusted.max(now);
        let file = PersistedFile {
            config: wire.clone(),
            last_trusted_time: trusted,
        };
        // The verified config is already enforced in memory; a disk
        // failure must not report rejection (a retry would then hit
        // epoch rollback). Warn and keep enforcing.
        match write_atomic(&inner.cache_path, &file) {
            Ok(()) => state.last_persisted_trusted = trusted,
            Err(e) => warn!(
                error = %e,
                "failed to persist signed config cache; enforcing in memory"
            ),
        }
        Ok(())
    }

    /// Signed fee terms locked for a new invoice, resolved by core
    /// from the cached verified config (merchant override, operator
    /// override, weekly tier, default). `None` when standalone or no
    /// verified config is cached; invoice creation already pauses in
    /// the second case, so fees never fall back silently under a pin.
    #[must_use]
    pub fn locked_fee_terms(
        &self,
        merchant_id: Option<&str>,
        weekly_volume_usd_micros: u64,
    ) -> Option<LockedFeeTerms> {
        let inner = self.inner.as_ref()?;
        let state = inner.state.lock().ok()?;
        state
            .cache
            .config()
            .map(|cfg| lock_fee_terms(cfg, weekly_volume_usd_micros, merchant_id))
    }

    /// C30: registers the operator's pinned factory/collector pair
    /// per chain. Without this, collector changes are refused and
    /// invoice creation keeps the pinned factory exactly as before.
    /// With the `config-sync` feature off there is no collector
    /// surface at all.
    pub fn init_collector_targets(
        &self,
        targets: &[(u64, [u8; 20], [u8; 20])],
    ) -> Result<(), String> {
        #[cfg(not(feature = "config-sync"))]
        {
            let _ = targets;
            return Ok(());
        }
        #[cfg(feature = "config-sync")]
        {
            let inner = self
                .inner
                .as_ref()
                .ok_or_else(|| "signed config gate is disabled".to_string())?;
            let limits = collector::limits_from_env()?;
            let gate = collector::CollectorGate::new(
                &inner.operator_id,
                targets,
                limits,
                &inner.cache_path,
            )?;
            let mut state = inner
                .state
                .lock()
                .map_err(|_| "signed config lock poisoned".to_string())?;
            state.collector = Some(gate);
            Ok(())
        }
    }

    /// C30: builds collector targets from the configured factories
    /// plus `PLATFORM_COLLECTOR_<chainId>` environment pins. A chain
    /// without a collector pin keeps standalone behaviour; an
    /// invalid pin fails startup closed.
    pub fn init_collector_from_env(
        &self,
        factories: &std::collections::HashMap<u64, [u8; 20]>,
    ) -> Result<(), String> {
        let mut targets = Vec::new();
        for (&chain_id, &factory) in factories {
            if let Some(raw) = crate::env_non_empty(&format!("PLATFORM_COLLECTOR_{chain_id}")) {
                let collector = sweeproute_core::evm::parse_address(&raw)
                    .map_err(|e| format!("PLATFORM_COLLECTOR_{chain_id} invalid: {e}"))?;
                targets.push((chain_id, factory, collector));
            }
        }
        if targets.is_empty() {
            return Ok(());
        }
        self.init_collector_targets(&targets)
    }

    /// C30: verifies a signed collector change into its operator
    /// notice period. It never takes effect here.
    pub fn apply_collector_change(
        &self,
        wire: &WireCollectorChange,
        now: u64,
    ) -> Result<(), String> {
        #[cfg(not(feature = "config-sync"))]
        {
            let _ = (wire, now);
            Err("platform collector change module is not compiled in (config-sync off)".to_string())
        }
        #[cfg(feature = "config-sync")]
        {
            let inner = self
                .inner
                .as_ref()
                .ok_or_else(|| "signed config gate is disabled".to_string())?;
            let pin = |id: &str| (id == inner.key_id).then_some(inner.public_key);
            let mut state = inner
                .state
                .lock()
                .map_err(|_| "signed config lock poisoned".to_string())?;
            let gate = state
                .collector
                .as_mut()
                .ok_or_else(|| "no collector target configured (fail-closed)".to_string())?;
            gate.propose(wire, &pin, now)
        }
    }

    /// C30: operator veto of a pending collector change.
    pub fn veto_collector_change(
        &self,
        chain_id: u64,
        epoch: u64,
        vetoed_by: &str,
        now: u64,
    ) -> Result<(), String> {
        #[cfg(not(feature = "config-sync"))]
        {
            let _ = (chain_id, epoch, vetoed_by, now);
            Err("platform collector change module is not compiled in (config-sync off)".to_string())
        }
        #[cfg(feature = "config-sync")]
        {
            let inner = self
                .inner
                .as_ref()
                .ok_or_else(|| "signed config gate is disabled".to_string())?;
            let mut state = inner
                .state
                .lock()
                .map_err(|_| "signed config lock poisoned".to_string())?;
            let gate = state
                .collector
                .as_mut()
                .ok_or_else(|| "no collector target configured (fail-closed)".to_string())?;
            gate.veto(chain_id, epoch, vetoed_by, now)
        }
    }

    /// C30: locks the factory/collector pair for one new invoice.
    /// `None` keeps the caller's pinned factory exactly as before.
    /// Existing deposits are never consulted or changed here.
    #[must_use]
    pub fn lock_collector(
        &self,
        chain_id: u64,
        now: u64,
    ) -> Option<sweeproute_core::signedconfig::collector::LockedCollector> {
        #[cfg(not(feature = "config-sync"))]
        {
            let _ = (chain_id, now);
            None
        }
        #[cfg(feature = "config-sync")]
        {
            let inner = self.inner.as_ref()?;
            let mut state = inner.state.lock().ok()?;
            state
                .collector
                .as_mut()
                .and_then(|gate| gate.lock_for_new_invoice(chain_id, now))
        }
    }

    /// C30: append-only collector audit log text.
    pub fn collector_audit_text(&self) -> Result<String, String> {
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| "signed config gate is disabled".to_string())?;
        let state = inner
            .state
            .lock()
            .map_err(|_| "signed config lock poisoned".to_string())?;
        match &state.collector {
            Some(gate) => gate.audit_text(),
            None => Ok(String::new()),
        }
    }

    pub fn may_create_invoice(&self, now: u64) -> Result<(), String> {
        let Some(inner) = &self.inner else {
            return Ok(());
        };
        let mut state = inner
            .state
            .lock()
            .map_err(|_| "signed config lock poisoned".to_string())?;
        state.cache.observe_time(now);
        // Persist the trusted-time ratchet at most every 300s; a
        // restart with a rolled-back clock can extend grace by at
        // most that bound.
        if state.cache.config().is_some() && now >= state.last_persisted_trusted.saturating_add(300)
        {
            if let Some(wire) = state.last_wire.clone() {
                let file = PersistedFile {
                    config: wire,
                    last_trusted_time: now,
                };
                match write_atomic(&inner.cache_path, &file) {
                    Ok(()) => state.last_persisted_trusted = now,
                    Err(e) => warn!(
                        error = %e,
                        "failed to persist signed config trusted time; continuing with in-memory ratchet"
                    ),
                }
            }
        }
        let licence = state.cache.state(now);
        if core_may_create_invoice(licence) {
            Ok(())
        } else {
            Err(licence_state_name(licence).to_string())
        }
    }

    #[cfg(test)]
    /// Existing paid deposits always settle. Sweeper, watcher and
    /// webhook paths never consult this gate (C29); only new invoice
    /// creation checks `may_create_invoice`. Mirrors the core rule.
    #[must_use]
    pub fn may_settle_existing(&self, now: u64) -> bool {
        let state = match &self.inner {
            None => LicenceState::NoLicence,
            Some(inner) => inner
                .state
                .lock()
                .map_or(LicenceState::NoLicence, |state| state.cache.state(now)),
        };
        core_may_settle_existing(state)
    }

    pub async fn sync_once(
        &self,
        endpoints: &[String],
        http: &reqwest::Client,
        now: u64,
    ) -> Result<(), String> {
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| "signed config gate is disabled".to_string())?;
        if endpoints.is_empty() {
            return Err("no cloud endpoints configured".to_string());
        }
        let Some(operator_key) = &inner.operator_key else {
            return Err(
                "operator key not configured: shadow /operator/config requires a config-read key from the node secret manager"
                    .to_string(),
            );
        };
        let bearer = operator_key.bearer_secret()?;
        let operator_key_id = operator_key.key_id.clone();
        let mut last_err = "no cloud endpoints configured".to_string();
        for endpoint in endpoints {
            let base = endpoint.trim().trim_end_matches('/');
            if base.is_empty() {
                continue;
            }
            if let Err(e) = validate_sync_endpoint(base) {
                last_err = e;
                continue;
            }
            let url = format!("{base}/operator/config");
            match http
                .get(&url)
                .header("x-operator-key-id", &operator_key_id)
                .bearer_auth(bearer.expose_secret())
                .send()
                .await
            {
                Ok(resp) => {
                    let status = resp.status();
                    if !status.is_success() {
                        last_err = format!("{base} returned HTTP {status}");
                        continue;
                    }
                    // Cap the body: a hostile or broken cloud must
                    // not make the node buffer an unbounded reply.
                    // A real signed config is a few kilobytes.
                    let mut resp = resp;
                    let mut body: Vec<u8> = Vec::new();
                    let mut body_err: Option<String> = None;
                    loop {
                        match resp.chunk().await {
                            Ok(Some(chunk)) => {
                                if body.len() + chunk.len() > MAX_SYNC_BODY_BYTES {
                                    body_err = Some("signed config body too large".to_string());
                                    break;
                                }
                                body.extend_from_slice(&chunk);
                            }
                            Ok(None) => break,
                            Err(e) => {
                                body_err = Some(format!("reading body failed: {e}"));
                                break;
                            }
                        }
                    }
                    if let Some(e) = body_err {
                        last_err = format!("invalid signed config from {base}: {e}");
                        continue;
                    }
                    let wire: WireConfig = match parse_sync_body(&body) {
                        Ok(wire) => wire,
                        Err(e) => {
                            last_err = format!("invalid signed config JSON from {base}: {e}");
                            continue;
                        }
                    };
                    match self.apply_wire(&wire, now) {
                        Ok(()) => return Ok(()),
                        Err(e) => {
                            last_err = format!("signed config from {base} rejected: {e}");
                        }
                    }
                }
                Err(e) => {
                    last_err = format!("{base} unreachable: {e}");
                }
            }
        }
        Err(last_err)
    }
}

pub async fn run_sync_loop(
    gate: Arc<SignedConfigGate>,
    endpoints: Vec<String>,
    interval_secs: u64,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let http = match reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(4)
        .build()
    {
        Ok(client) => client,
        Err(e) => {
            warn!(
                error = %e,
                "signed config sync worker failed to build HTTP client; not starting"
            );
            return;
        }
    };
    let interval_secs = interval_secs.max(1);
    info!(
        endpoints = endpoints.len(),
        interval_secs, "signed config sync worker started (C29)"
    );
    let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let now = unix_now();
                if let Err(e) = gate.sync_once(&endpoints, &http, now).await {
                    warn!(
                        error = %e,
                        state = gate.state_name(now),
                        epoch = ?gate.epoch(),
                        "signed config sync failed; cached policy unchanged"
                    );
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("signed config sync worker stopped");
                    break;
                }
            }
        }
    }
}

#[must_use]
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// Shadow `GET /operator/config` answers an envelope
/// `{epoch, config, signatureHex}`. A bare wire config or any
/// other shape is rejected without touching the cache.
fn parse_sync_body(body: &[u8]) -> Result<WireConfig, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Envelope {
        epoch: u64,
        config: WireConfig,
        signature_hex: String,
    }
    let envelope: Envelope =
        serde_json::from_slice(body).map_err(|e| format!("invalid signed config envelope: {e}"))?;
    if envelope.epoch != envelope.config.epoch
        || envelope.signature_hex != envelope.config.signature_hex
    {
        return Err("signed config envelope epoch/signature mismatch".to_string());
    }
    Ok(envelope.config)
}

/// The config-read credential travels only over HTTPS, except an
/// explicit loopback endpoint for local testnet proof.
fn validate_sync_endpoint(base: &str) -> Result<(), String> {
    // No userinfo, query, fragment, whitespace or backslash: the
    // credential must go to exactly the host the operator wrote,
    // with `/operator/config` appended to a plain path prefix.
    let authority = base.split("://").nth(1).unwrap_or_default();
    let host_part = authority.split('/').next().unwrap_or_default();
    if base
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '\\'))
        || host_part.is_empty()
        || host_part.contains('@')
    {
        return Err(format!(
            "refusing to send operator key to malformed cloud endpoint {base}"
        ));
    }
    let lower = base.to_ascii_lowercase();
    if lower.starts_with("https://") {
        return Ok(());
    }
    let loopback = ["http://127.0.0.1", "http://localhost", "http://[::1]"]
        .iter()
        .any(|prefix| {
            lower == *prefix
                || lower
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with(':') || rest.starts_with('/'))
        });
    if loopback {
        return Ok(());
    }
    Err(format!(
        "refusing to send operator key to non-HTTPS cloud endpoint {base}"
    ))
}

fn normalized_input(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// `OPERATOR_KEY_ID` plus `OPERATOR_KEY_SECRET_REF`. The reference
/// must be a secret-manager reference; a plaintext key in the
/// environment is refused and never echoed.
fn parse_operator_key_inputs(
    key_id: Option<String>,
    secret_ref: Option<String>,
) -> Result<Option<(String, SecretRef)>, String> {
    match (normalized_input(key_id), normalized_input(secret_ref)) {
        (None, None) => Ok(None),
        (Some(key_id), Some(secret_ref)) => {
            // Sent as a header value: visible ASCII only, bounded,
            // so a malformed id can never break or smuggle headers.
            if key_id.len() > 128 || !key_id.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(
                    "OPERATOR_KEY_ID must be 1-128 visible ASCII characters with no spaces"
                        .to_string(),
                );
            }
            let reference = SecretRef::parse(&secret_ref).map_err(|_| {
                "OPERATOR_KEY_SECRET_REF must be a secret://file/<name> reference into the node secret manager, never a plaintext key"
                    .to_string()
            })?;
            Ok(Some((key_id, reference)))
        }
        _ => Err(
            "operator key is partially configured: set both OPERATOR_KEY_ID and OPERATOR_KEY_SECRET_REF, or leave both empty"
                .to_string(),
        ),
    }
}

fn parse_pin_inputs(
    operator_id: Option<String>,
    key_id: Option<String>,
    public_key_hex: Option<String>,
) -> Result<Option<PinConfig>, String> {
    match (
        normalized_input(operator_id),
        normalized_input(key_id),
        normalized_input(public_key_hex),
    ) {
        (None, None, None) => Ok(None),
        (Some(operator_id), Some(key_id), Some(public_key_hex)) => {
            let bytes = hex::decode(&public_key_hex).map_err(|e| {
                format!("CLOUD_CONFIG_PUBLIC_KEY_HEX is not valid hex (public key only): {e}")
            })?;
            let public_key: [u8; 32] = bytes.try_into().map_err(|bytes: Vec<u8>| {
                format!(
                    "CLOUD_CONFIG_PUBLIC_KEY_HEX must be exactly 64 hex characters (32-byte public key), got {}",
                    bytes.len() * 2
                )
            })?;
            Ok(Some(PinConfig {
                operator_id,
                key_id,
                public_key,
            }))
        }
        _ => Err(
            "signed config pin is partially configured: set all of OPERATOR_ID, CLOUD_CONFIG_KEY_ID and CLOUD_CONFIG_PUBLIC_KEY_HEX, or leave all three empty for standalone"
                .to_string(),
        ),
    }
}

fn write_atomic(path: &Path, file: &PersistedFile) -> Result<(), String> {
    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let bytes = serde_json::to_vec(file)
        .map_err(|e| format!("failed to serialize signed config cache: {e}"))?;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = parent {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("failed to create cache directory {}: {e}", dir.display()))?;
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid signed config cache path {}", path.display()))?;
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp_name = format!(".{name}.tmp-{}-{seq}", std::process::id());
    let temp_path = match parent {
        Some(dir) => dir.join(&temp_name),
        None => PathBuf::from(&temp_name),
    };
    let mut options = OpenOptions::new();
    // create_new, never truncate: a pre-planted temp path or
    // symlink must fail closed instead of being followed.
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut temp_file = options.open(&temp_path).map_err(|e| {
        format!(
            "failed to open temp cache file {}: {e}",
            temp_path.display()
        )
    })?;
    let write_result = temp_file
        .write_all(&bytes)
        .and_then(|()| temp_file.sync_all());
    drop(temp_file);
    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&temp_path);
        return Err(format!("failed to write temp cache file: {e}"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(&temp_path, std::fs::Permissions::from_mode(0o600))
        {
            let _ = std::fs::remove_file(&temp_path);
            return Err(format!("failed to set cache file permissions: {e}"));
        }
    }
    if let Err(e) = std::fs::rename(&temp_path, path) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(format!(
            "failed to persist signed config cache to {}: {e}",
            path.display()
        ));
    }
    Ok(())
}

fn config_error_name(err: ConfigError) -> &'static str {
    match err {
        ConfigError::Unsigned => "unsigned",
        ConfigError::BadSignature => "bad_signature",
        ConfigError::UnknownKey => "unknown_key",
        ConfigError::EpochRollback => "epoch_rollback",
        ConfigError::WrongOperator => "wrong_operator",
        ConfigError::InvalidPolicy(_) => "invalid_policy",
    }
}

fn licence_state_name(state: LicenceState) -> &'static str {
    match state {
        LicenceState::Active => "active",
        LicenceState::Grace => "grace",
        LicenceState::Expired => "expired",
        LicenceState::Revoked => "revoked",
        LicenceState::RevocationGrace => "revocation_grace",
        LicenceState::NoLicence => "no_licence",
    }
}
