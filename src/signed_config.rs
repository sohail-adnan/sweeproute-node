//! EXT-01 / C29 signed-config adapter: wire JSON, file cache, pin
//! loading and cloud sync around the pure policy in
//! `sweeproute_core::signedconfig`. Verification, licence states,
//! revocation modes and fee policy stay in core; this module only
//! owns IO, environment parsing and the background loop.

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

use serde::{Deserialize, Serialize};
use sweeproute_core::signedconfig::{
    may_create_invoice as core_may_create_invoice, may_settle_existing as core_may_settle_existing,
    CachedConfig, ConfigError, FeePolicy, FeeTerms, LicenceState, MerchantOverride, RevocationMode,
    SignedConfig, VolumeTier,
};
use tracing::{info, warn};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireFeeTerms {
    pub flat_micros: u32,
    pub platform_bps: u16,
}

impl From<&FeeTerms> for WireFeeTerms {
    fn from(terms: &FeeTerms) -> Self {
        Self {
            flat_micros: terms.flat_micros,
            platform_bps: terms.platform_bps,
        }
    }
}

impl From<WireFeeTerms> for FeeTerms {
    fn from(terms: WireFeeTerms) -> Self {
        Self {
            flat_micros: terms.flat_micros,
            platform_bps: terms.platform_bps,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireVolumeTier {
    pub min_weekly_volume_usd_micros: u64,
    pub terms: WireFeeTerms,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireMerchantOverride {
    pub merchant_id: String,
    pub terms: WireFeeTerms,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireFeePolicy {
    pub default_terms: WireFeeTerms,
    pub tiers: Vec<WireVolumeTier>,
    #[serde(default)]
    pub operator_override: Option<WireFeeTerms>,
    #[serde(default)]
    pub merchant_overrides: Vec<WireMerchantOverride>,
    pub operator_markup_bps: u16,
    pub operator_bps_cap: u16,
}

impl From<&FeePolicy> for WireFeePolicy {
    fn from(policy: &FeePolicy) -> Self {
        Self {
            default_terms: WireFeeTerms::from(&policy.default_terms),
            tiers: policy
                .tiers
                .iter()
                .map(|tier| WireVolumeTier {
                    min_weekly_volume_usd_micros: tier.min_weekly_volume_usd_micros,
                    terms: WireFeeTerms::from(&tier.terms),
                })
                .collect(),
            operator_override: policy.operator_override.as_ref().map(WireFeeTerms::from),
            merchant_overrides: policy
                .merchant_overrides
                .iter()
                .map(|over| WireMerchantOverride {
                    merchant_id: over.merchant_id.clone(),
                    terms: WireFeeTerms::from(&over.terms),
                })
                .collect(),
            operator_markup_bps: policy.operator_markup_bps,
            operator_bps_cap: policy.operator_bps_cap,
        }
    }
}

impl From<WireFeePolicy> for FeePolicy {
    fn from(policy: WireFeePolicy) -> Self {
        Self {
            default_terms: FeeTerms::from(policy.default_terms),
            tiers: policy
                .tiers
                .into_iter()
                .map(|tier| VolumeTier {
                    min_weekly_volume_usd_micros: tier.min_weekly_volume_usd_micros,
                    terms: FeeTerms::from(tier.terms),
                })
                .collect(),
            operator_override: policy.operator_override.map(FeeTerms::from),
            merchant_overrides: policy
                .merchant_overrides
                .into_iter()
                .map(|over| MerchantOverride {
                    merchant_id: over.merchant_id,
                    terms: FeeTerms::from(over.terms),
                })
                .collect(),
            operator_markup_bps: policy.operator_markup_bps,
            operator_bps_cap: policy.operator_bps_cap,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireConfig {
    pub key_id: String,
    pub operator_id: String,
    pub epoch: u64,
    pub issued_at: u64,
    pub expires_at: u64,
    pub grace_secs: u64,
    pub revoked_at: u64,
    pub revocation_mode: String,
    pub revocation_grace_days: u32,
    pub revocation_reason_code: u16,
    pub revocation_effective_at: u64,
    pub revocation_requested_by: String,
    pub revocation_second_approver: String,
    pub fee_policy: WireFeePolicy,
    pub flags: u64,
    pub signature_hex: String,
}

impl WireConfig {
    /// Wire producer half of the contract (cloud side / tests); the
    /// node itself only consumes wire configs.
    #[allow(dead_code)]
    #[must_use]
    pub fn from_signed(cfg: &SignedConfig, signature: &[u8]) -> Self {
        Self {
            key_id: cfg.key_id.clone(),
            operator_id: cfg.operator_id.clone(),
            epoch: cfg.epoch,
            issued_at: cfg.issued_at,
            expires_at: cfg.expires_at,
            grace_secs: cfg.grace_secs,
            revoked_at: cfg.revoked_at,
            revocation_mode: match cfg.revocation_mode {
                RevocationMode::Immediate => "immediate",
                RevocationMode::Grace => "grace",
            }
            .to_string(),
            revocation_grace_days: cfg.revocation_grace_days,
            revocation_reason_code: cfg.revocation_reason_code,
            revocation_effective_at: cfg.revocation_effective_at,
            revocation_requested_by: cfg.revocation_requested_by.clone(),
            revocation_second_approver: cfg.revocation_second_approver.clone(),
            fee_policy: WireFeePolicy::from(&cfg.fee_policy),
            flags: cfg.flags,
            signature_hex: hex::encode(signature),
        }
    }

    pub fn into_signed(&self) -> Result<SignedConfig, String> {
        let revocation_mode = match self.revocation_mode.as_str() {
            "immediate" => RevocationMode::Immediate,
            "grace" => RevocationMode::Grace,
            other => return Err(format!("unknown revocationMode '{other}'")),
        };
        Ok(SignedConfig {
            key_id: self.key_id.clone(),
            operator_id: self.operator_id.clone(),
            epoch: self.epoch,
            issued_at: self.issued_at,
            expires_at: self.expires_at,
            grace_secs: self.grace_secs,
            revoked_at: self.revoked_at,
            revocation_mode,
            revocation_grace_days: self.revocation_grace_days,
            revocation_reason_code: self.revocation_reason_code,
            revocation_effective_at: self.revocation_effective_at,
            revocation_requested_by: self.revocation_requested_by.clone(),
            revocation_second_approver: self.revocation_second_approver.clone(),
            fee_policy: FeePolicy::from(self.fee_policy.clone()),
            flags: self.flags,
        })
    }

    pub fn signature_bytes(&self) -> Result<Vec<u8>, String> {
        let raw = self.signature_hex.trim();
        if raw.is_empty() {
            return Err("unsigned: empty signatureHex".to_string());
        }
        hex::decode(raw).map_err(|e| format!("invalid signatureHex: {e}"))
    }

    pub fn decode(&self) -> Result<(SignedConfig, Vec<u8>), String> {
        Ok((self.into_signed()?, self.signature_bytes()?))
    }
}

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

struct GateInner {
    key_id: String,
    public_key: [u8; 32],
    operator_id: String,
    cache_path: PathBuf,
    cache: Mutex<CachedConfig>,
    last_wire: Mutex<Option<WireConfig>>,
    last_persisted_trusted: Mutex<u64>,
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
        let mut cache = match self.cache.lock() {
            Ok(cache) => cache,
            Err(e) => {
                warn!(
                    path = %self.cache_path.display(),
                    error = %e,
                    "signed config cache lock poisoned; ignored (fail closed)"
                );
                return;
            }
        };
        if let Err(e) = cache.apply(cfg, &sig, &pin, 0) {
            warn!(
                path = %self.cache_path.display(),
                error = config_error_name(e),
                "signed config cache rejected; ignored (fail closed)"
            );
            return;
        }
        cache.observe_time(file.last_trusted_time);
        drop(cache);
        if let Ok(mut last_wire) = self.last_wire.lock() {
            *last_wire = Some(file.config);
        }
        if let Ok(mut persisted) = self.last_persisted_trusted.lock() {
            *persisted = file.last_trusted_time;
        }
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

    fn enabled(
        operator_id: String,
        key_id: String,
        public_key: [u8; 32],
        cache_path: PathBuf,
    ) -> Self {
        let inner = GateInner {
            key_id,
            public_key,
            cache: Mutex::new(CachedConfig::new(&operator_id)),
            operator_id,
            cache_path,
            last_wire: Mutex::new(None),
            last_persisted_trusted: Mutex::new(0),
        };
        inner.load_cached();
        Self { inner: Some(inner) }
    }

    pub fn from_env() -> Result<Self, String> {
        let pin = parse_pin_inputs(
            env::var("OPERATOR_ID").ok(),
            env::var("CLOUD_CONFIG_KEY_ID").ok(),
            env::var("CLOUD_CONFIG_PUBLIC_KEY_HEX").ok(),
        )?;
        let Some(pin) = pin else {
            return Ok(Self::disabled());
        };
        let cache_path = env_non_empty("SIGNED_CONFIG_CACHE_PATH")
            .map(PathBuf::from)
            .or_else(|| {
                env_non_empty("DATA_DIR").map(|dir| PathBuf::from(dir).join("signed-config.json"))
            })
            .unwrap_or_else(|| PathBuf::from("signed-config.json"));
        Ok(Self::enabled(
            pin.operator_id,
            pin.key_id,
            pin.public_key,
            cache_path,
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
                .cache
                .lock()
                .ok()
                .and_then(|cache| cache.config().map(|cfg| cfg.epoch))
        })
    }

    #[must_use]
    pub fn state_name(&self, wall: u64) -> &'static str {
        match &self.inner {
            None => "disabled",
            Some(inner) => inner
                .cache
                .lock()
                .map_or("unavailable", |cache| licence_state_name(cache.state(wall))),
        }
    }

    pub fn apply_wire(&self, wire: &WireConfig, now: u64) -> Result<(), String> {
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| "signed config gate is disabled".to_string())?;
        let (cfg, sig) = wire.decode()?;
        let pin = |id: &str| (id == inner.key_id).then_some(inner.public_key);
        let mut cache = inner
            .cache
            .lock()
            .map_err(|_| "signed config cache lock poisoned".to_string())?;
        cache
            .apply(cfg, &sig, &pin, now)
            .map_err(config_error_name)?;
        {
            let mut last_wire = inner
                .last_wire
                .lock()
                .map_err(|_| "signed config cache lock poisoned".to_string())?;
            *last_wire = Some(wire.clone());
        }
        let mut persisted = inner
            .last_persisted_trusted
            .lock()
            .map_err(|_| "signed config cache lock poisoned".to_string())?;
        let trusted = (*persisted).max(now);
        let file = PersistedFile {
            config: wire.clone(),
            last_trusted_time: trusted,
        };
        // The verified config is already enforced in memory; a disk
        // failure must not report rejection (a retry would then hit
        // epoch rollback). Warn and keep enforcing.
        match write_atomic(&inner.cache_path, &file) {
            Ok(()) => *persisted = trusted,
            Err(e) => warn!(
                error = %e,
                "failed to persist signed config cache; enforcing in memory"
            ),
        }
        Ok(())
    }

    pub fn may_create_invoice(&self, now: u64) -> Result<(), String> {
        let Some(inner) = &self.inner else {
            return Ok(());
        };
        let mut cache = inner
            .cache
            .lock()
            .map_err(|_| "signed config lock poisoned".to_string())?;
        cache.observe_time(now);
        if cache.config().is_some() {
            let persisted_before = match inner.last_persisted_trusted.lock() {
                Ok(guard) => *guard,
                Err(_) => now,
            };
            // Persist the trusted-time ratchet at most every 300s;
            // a restart with a rolled-back clock can extend grace
            // by at most that bound.
            if now >= persisted_before.saturating_add(300) {
                let wire = match inner.last_wire.lock() {
                    Ok(guard) => guard.clone(),
                    Err(_) => None,
                };
                if let Some(wire) = wire {
                    let file = PersistedFile {
                        config: wire,
                        last_trusted_time: now,
                    };
                    match write_atomic(&inner.cache_path, &file) {
                        Ok(()) => {
                            if let Ok(mut guard) = inner.last_persisted_trusted.lock() {
                                *guard = now;
                            }
                        }
                        Err(e) => warn!(
                            error = %e,
                            "failed to persist signed config trusted time; continuing with in-memory ratchet"
                        ),
                    }
                }
            }
        }
        let state = cache.state(now);
        if core_may_create_invoice(state) {
            Ok(())
        } else {
            Err(licence_state_name(state).to_string())
        }
    }

    #[allow(dead_code)]
    /// Existing paid deposits always settle. Sweeper, watcher and
    /// webhook paths never consult this gate (C29); only new invoice
    /// creation checks `may_create_invoice`. Mirrors the core rule.
    #[must_use]
    pub fn may_settle_existing(&self, now: u64) -> bool {
        let state = match &self.inner {
            None => LicenceState::NoLicence,
            Some(inner) => inner
                .cache
                .lock()
                .map_or(LicenceState::NoLicence, |cache| cache.state(now)),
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
        let operator_id = inner.operator_id.clone();
        let mut last_err = "no cloud endpoints configured".to_string();
        for endpoint in endpoints {
            let base = endpoint.trim().trim_end_matches('/');
            if base.is_empty() {
                continue;
            }
            let url = format!("{base}/api/operator/signed-config");
            match http
                .get(&url)
                .header("x-operator-id", &operator_id)
                .send()
                .await
            {
                Ok(resp) => {
                    let status = resp.status();
                    if !status.is_success() {
                        last_err = format!("{base} returned HTTP {status}");
                        continue;
                    }
                    let wire: WireConfig = match resp.json().await {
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
                            continue;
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

fn env_non_empty(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn parse_pin_inputs(
    operator_id: Option<String>,
    key_id: Option<String>,
    public_key_hex: Option<String>,
) -> Result<Option<PinConfig>, String> {
    let normalized = |value: Option<String>| {
        value
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    match (
        normalized(operator_id),
        normalized(key_id),
        normalized(public_key_hex),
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
    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp_name = format!(".{name}.tmp-{}-{seq}", std::process::id());
    let temp_path = match parent {
        Some(dir) => dir.join(&temp_name),
        None => PathBuf::from(&temp_name),
    };
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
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

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use sweeproute_core::signedconfig::canonical_bytes;

    const KEY_ID: &str = "platform-test";
    const OPERATOR_ID: &str = "op-A";

    fn signing_key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn public_key() -> [u8; 32] {
        signing_key().verifying_key().to_bytes()
    }

    fn wire_for(cfg: &SignedConfig) -> WireConfig {
        let sig = signing_key().sign(&canonical_bytes(cfg)).to_bytes();
        WireConfig::from_signed(cfg, &sig)
    }

    fn base_config(epoch: u64) -> SignedConfig {
        SignedConfig {
            key_id: KEY_ID.to_string(),
            operator_id: OPERATOR_ID.to_string(),
            epoch,
            issued_at: 1_000,
            expires_at: 10_000,
            grace_secs: 1_000,
            revoked_at: 0,
            revocation_mode: RevocationMode::Grace,
            revocation_grace_days: 0,
            revocation_reason_code: 0,
            revocation_effective_at: 0,
            revocation_requested_by: String::new(),
            revocation_second_approver: String::new(),
            fee_policy: FeePolicy::platform_default(),
            flags: 0,
        }
    }

    fn temp_cache_path(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sweeproute-c29-{}-{tag}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp cache dir");
        dir.join("signed-config.json")
    }

    fn test_gate(path: PathBuf) -> SignedConfigGate {
        SignedConfigGate::enabled(
            OPERATOR_ID.to_string(),
            KEY_ID.to_string(),
            public_key(),
            path,
        )
    }

    #[test]
    fn c29_tamper_rejected_previous_cache_intact() {
        let path = temp_cache_path("tamper");
        let gate = test_gate(path.clone());
        let original = wire_for(&base_config(7));
        gate.apply_wire(&original, 1_000).expect("valid config");
        let persisted_before = std::fs::read(&path).expect("persisted cache");

        let mut tampered = wire_for(&base_config(8));
        tampered.expires_at += 1;
        let err = gate.apply_wire(&tampered, 1_100).unwrap_err();
        assert!(err.contains("bad_signature"), "{err}");
        assert_eq!(gate.epoch(), Some(7));
        assert_eq!(gate.state_name(1_100), "active");
        assert!(gate.may_create_invoice(1_100).is_ok());
        assert_eq!(
            std::fs::read(&path).expect("cache still present"),
            persisted_before
        );
    }

    #[test]
    fn c29_unsigned_rejected() {
        let gate = test_gate(temp_cache_path("unsigned"));
        let unsigned = wire_for(&base_config(1));
        let mut unsigned = unsigned;
        unsigned.signature_hex.clear();
        let err = gate.apply_wire(&unsigned, 1_000).unwrap_err();
        assert!(err.contains("unsigned"), "{err}");
        assert_eq!(gate.epoch(), None);
        assert_eq!(gate.state_name(1_000), "no_licence");
    }

    #[test]
    fn c29_old_epoch_rollback_rejected() {
        let gate = test_gate(temp_cache_path("rollback"));
        gate.apply_wire(&wire_for(&base_config(8)), 1_000)
            .expect("epoch 8 applies");
        let err = gate
            .apply_wire(&wire_for(&base_config(7)), 1_100)
            .unwrap_err();
        assert!(err.contains("epoch_rollback"), "{err}");
        let err = gate
            .apply_wire(&wire_for(&base_config(8)), 1_200)
            .unwrap_err();
        assert!(err.contains("epoch_rollback"), "{err}");
        assert_eq!(gate.epoch(), Some(8));
        assert_eq!(gate.state_name(1_200), "active");
    }

    #[test]
    fn c29_immediate_revocation_pauses_new_invoices() {
        let gate = test_gate(temp_cache_path("immediate"));
        let mut cfg = base_config(3);
        cfg.revoked_at = 5_000;
        cfg.revocation_mode = RevocationMode::Immediate;
        cfg.revocation_reason_code = 42;
        cfg.revocation_effective_at = 5_000;
        cfg.revocation_requested_by = "admin-1".to_string();
        cfg.revocation_second_approver = "admin-2".to_string();
        gate.apply_wire(&wire_for(&cfg), 1_000)
            .expect("valid revocation");
        assert_eq!(gate.state_name(1_000), "revoked");
        let err = gate.may_create_invoice(1_000).unwrap_err();
        assert_eq!(err, "revoked");
        assert!(gate.may_settle_existing(1_000));
        assert!(gate.may_settle_existing(50_000));
    }

    #[test]
    fn c29_grace_revocation_allows_until_effective() {
        let gate = test_gate(temp_cache_path("grace"));
        let mut cfg = base_config(4);
        cfg.revoked_at = 5_000;
        cfg.revocation_mode = RevocationMode::Grace;
        cfg.revocation_grace_days = 2;
        cfg.revocation_effective_at = 5_000 + 2 * 86_400;
        cfg.revocation_reason_code = 7;
        cfg.revocation_requested_by = "admin-1".to_string();
        let effective = cfg.revocation_effective_at;
        gate.apply_wire(&wire_for(&cfg), 1_000)
            .expect("valid grace revocation");
        assert_eq!(gate.state_name(effective - 1), "revocation_grace");
        assert!(gate.may_create_invoice(effective - 1).is_ok());
        assert!(gate.may_settle_existing(effective - 1));
        assert_eq!(gate.state_name(effective), "revoked");
        assert_eq!(gate.may_create_invoice(effective).unwrap_err(), "revoked");
        assert_eq!(
            gate.may_create_invoice(effective + 100).unwrap_err(),
            "revoked"
        );
        assert!(gate.may_settle_existing(effective + 100));
    }

    #[tokio::test]
    async fn c29_outage_keeps_cached_policy_and_settle_always_true() {
        let gate = test_gate(temp_cache_path("outage"));
        gate.apply_wire(&wire_for(&base_config(5)), 1_000)
            .expect("active config");
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(1))
            .build()
            .expect("test http client");
        let err = gate
            .sync_once(&["http://127.0.0.1:9".to_string()], &http, 2_000)
            .await
            .unwrap_err();
        assert!(err.contains("unreachable"), "{err}");
        assert_eq!(gate.epoch(), Some(5));
        assert_eq!(gate.state_name(2_000), "active");
        assert!(gate.may_create_invoice(2_000).is_ok());
        assert!(gate.may_settle_existing(2_000));
        assert_eq!(gate.state_name(11_000), "grace");
        assert!(gate.may_create_invoice(11_000).is_ok());
        assert!(gate.may_settle_existing(11_000));
        assert_eq!(gate.state_name(11_001), "expired");
        assert_eq!(gate.may_create_invoice(11_001).unwrap_err(), "expired");
        assert!(gate.may_settle_existing(11_001));
    }

    #[test]
    fn c29_cache_persists_and_reloads() {
        let path = temp_cache_path("persist");
        let gate = test_gate(path.clone());
        let mut cfg = base_config(5);
        cfg.revoked_at = 5_000;
        cfg.revocation_mode = RevocationMode::Immediate;
        cfg.revocation_reason_code = 9;
        cfg.revocation_effective_at = 5_000;
        cfg.revocation_requested_by = "admin-1".to_string();
        cfg.revocation_second_approver = "admin-2".to_string();
        gate.apply_wire(&wire_for(&cfg), 1_000)
            .expect("revoked config persists");
        assert!(path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path)
                .expect("cache metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let reloaded = test_gate(path);
        assert_eq!(reloaded.epoch(), Some(5));
        assert_eq!(reloaded.state_name(1_001), "revoked");
        assert_eq!(reloaded.may_create_invoice(1_001).unwrap_err(), "revoked");
        assert!(reloaded.may_settle_existing(1_001));
    }

    #[test]
    fn c29_tampered_cache_file_ignored() {
        let path = temp_cache_path("cache-tamper");
        let gate = test_gate(path.clone());
        gate.apply_wire(&wire_for(&base_config(6)), 1_000)
            .expect("valid config persists");
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read cache")).expect("cache json");
        let expires = value["config"]["expiresAt"].as_u64().expect("expiresAt");
        value["config"]["expiresAt"] = serde_json::json!(expires + 1);
        std::fs::write(&path, serde_json::to_vec(&value).expect("tampered json"))
            .expect("write tampered cache");

        let reloaded = test_gate(path);
        assert_eq!(reloaded.epoch(), None);
        assert_eq!(reloaded.state_name(1_000), "no_licence");
        assert_eq!(
            reloaded.may_create_invoice(1_000).unwrap_err(),
            "no_licence"
        );
        assert!(reloaded.may_settle_existing(1_000));
    }

    #[test]
    fn c29_disabled_allows_and_no_config_pauses() {
        let disabled = SignedConfigGate::disabled();
        assert!(!disabled.is_enabled());
        assert_eq!(disabled.epoch(), None);
        assert_eq!(disabled.state_name(1_000), "disabled");
        assert!(disabled.may_create_invoice(1_000).is_ok());
        assert!(disabled.may_settle_existing(1_000));
        assert_eq!(
            disabled
                .apply_wire(&wire_for(&base_config(1)), 1_000)
                .unwrap_err(),
            "signed config gate is disabled"
        );

        let enabled = test_gate(temp_cache_path("no-config"));
        assert!(enabled.is_enabled());
        assert_eq!(enabled.epoch(), None);
        assert_eq!(enabled.state_name(1_000), "no_licence");
        assert_eq!(enabled.may_create_invoice(1_000).unwrap_err(), "no_licence");
        assert!(enabled.may_settle_existing(1_000));
    }

    #[test]
    fn c29_wrong_operator_and_unknown_key_rejected() {
        let gate = test_gate(temp_cache_path("identity"));
        let mut wrong_operator = base_config(2);
        wrong_operator.operator_id = "op-B".to_string();
        let err = gate
            .apply_wire(&wire_for(&wrong_operator), 1_000)
            .unwrap_err();
        assert!(err.contains("wrong_operator"), "{err}");

        let mut unknown_key = base_config(2);
        unknown_key.key_id = "other-key".to_string();
        let err = gate.apply_wire(&wire_for(&unknown_key), 1_000).unwrap_err();
        assert!(err.contains("unknown_key"), "{err}");
        assert_eq!(gate.epoch(), None);
        assert_eq!(gate.state_name(1_000), "no_licence");
    }

    #[test]
    fn c29_partial_env_config_error() {
        assert!(parse_pin_inputs(None, None, None)
            .expect("all absent is disabled")
            .is_none());
        assert!(parse_pin_inputs(Some("  ".to_string()), None, None)
            .expect("blank is absent")
            .is_none());
        assert!(parse_pin_inputs(Some(OPERATOR_ID.to_string()), None, None).is_err());
        assert!(parse_pin_inputs(
            Some(OPERATOR_ID.to_string()),
            Some(KEY_ID.to_string()),
            None
        )
        .is_err());
        assert!(parse_pin_inputs(
            Some(OPERATOR_ID.to_string()),
            Some(KEY_ID.to_string()),
            Some("not-hex".to_string())
        )
        .is_err());
        assert!(parse_pin_inputs(
            Some(OPERATOR_ID.to_string()),
            Some(KEY_ID.to_string()),
            Some("00".to_string())
        )
        .is_err());
        let pin = parse_pin_inputs(
            Some(OPERATOR_ID.to_string()),
            Some(KEY_ID.to_string()),
            Some(hex::encode(public_key())),
        )
        .expect("valid pin")
        .expect("enabled pin");
        assert_eq!(pin.operator_id, OPERATOR_ID);
        assert_eq!(pin.key_id, KEY_ID);
        assert_eq!(pin.public_key, public_key());
    }
}
