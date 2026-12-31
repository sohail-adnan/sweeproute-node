//! The central-configuration surface (story N9): the read and
//! write shapes behind `GET`/`PUT /api/settings/config`.
//!
//! Honesty rules, enforced here rather than in the handler:
//! - Every key the [`Config`] snapshot carries is reported with
//!   its effective value and the source that supplied it
//!   (environment, configuration file, or built-in default), as
//!   far as this module can honestly know: a key present in the
//!   environment is an environment value even when the file also
//!   carries it, because the merged load prefers the environment.
//! - Secret-bearing keys are reported by name and set state only;
//!   their values never enter the report. A key is secret-bearing
//!   when it is a secret reference (its value names an entry in
//!   the secret manager), a credential-bearing endpoint
//!   (`SENTRY_DSN` embeds its key), or a path to credential
//!   material (the secret-backup passphrase and identity files).
//! - The snapshot is installed once at boot, so no write through
//!   this surface can honestly claim an immediate effect: every
//!   entry carries `applies_at = "restart"`, a write persists to
//!   the configuration file, validates through the same merged
//!   load a restart runs, and the response reports the value the
//!   next boot will see as the pending value.
//! - A key the environment sets is never written to the file:
//!   the environment would override the file at the next boot, so
//!   the write would be a lie. The entry says so instead.
//! - The three proposed control-map extensions (module switches,
//!   limiter parameters, chain RPC endpoints) are not approved
//!   stories: they are neither listed as editable nor writable
//!   here, only named in `excluded_groups` with their reason.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use super::persist::{file_values, restore, write_key, FileValue};
use super::{env_present, Config, ENV_KEYS, STRICT_ENV_KEYS};

/// Config keys carried by `Config` fields that the environment
/// provider cannot set (they arrive through the TOML file only):
/// the on-ramp and off-ramp fields declared after the env key
/// list was frozen.
const FILE_ONLY_KEYS: &[&str] = &[
    "ONRAMP_PROVIDER",
    "ONRAMP_API_KEY_REF",
    "ONRAMP_WEBHOOK_SECRET_REF",
    "ONRAMP_API_BASE_URL",
    "ONRAMP_FEE_BEARER",
    "ONRAMP_REFERRER_DOMAIN",
    "OFFRAMP_DAILY_CAP_MINOR",
    "OFFRAMP_CHANGE_COOLING_SECS",
];

/// Raw keys whose accessor reads the value as a number, so a
/// write must parse as an integer before it is stored. The names
/// are carried as one space-separated list — the list is data,
/// and this keeps it a single declaration the kind check reads.
const NUMERIC_RAW_KEYS: &str = "OPERATOR_MAX_PLATFORM_FLAT_MICROS OPERATOR_MAX_PLATFORM_BPS OPERATOR_COLLECTOR_MIN_NOTICE_SECS WATCHER_START_BLOCK_8453 WATCHER_START_BLOCK_84532 WATCHER_START_BLOCK_56 WATCHER_START_BLOCK_97 BASE_CONFIRMATIONS BASE_SEPOLIA_CONFIRMATIONS BSC_CONFIRMATIONS BSC_TESTNET_CONFIRMATIONS RELAYER_MIN_GAS_WEI SWEEPER_INTERVAL_SECS SWEEP_STUCK_ALERT_SECS SWEEP_RECONCILE_AFTER_SECS WATCHER_POLL_SECS WATCHER_INITIAL_LOOKBACK_BLOCKS WEBHOOK_POLL_SECS SWEEP_RECONCILE_LOOKBACK_BLOCKS ALERT_CHECK_SECS STUCK_SWEEP_ALERT_SECS BACKUP_MAX_AGE_SECS BACKUP_CHECK_SECS GMAIL_POLL_SECS OFFRAMP_DAILY_CAP_MINOR OFFRAMP_CHANGE_COOLING_SECS BLACKLIST_CHECK_SECS FEE_SWEEP_INTERVAL_SECS";

/// Raw keys whose accessor applies the exact-`true` comparison,
/// so a write must be the string `true` or `false`.
const BOOLEAN_RAW_KEYS: &[&str] = &[
    "COOKIE_SECURE",
    "ALLOW_INSECURE_HTTP_WEBHOOKS",
    "TELEMETRY_ENABLED",
    "MAINNET_ENABLED",
    "BLACKLIST_AUTO_PAUSE",
    "FEE_SWEEP_ENABLED",
];

const EXCLUSION_REASON: &str =
    "Awaiting the owner's decision on the proposed screens (control map: proposed extensions of story N9).";

/// One excluded proposed-extension group: named, with its keys
/// and the reason it stays outside this surface.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcludedConfigGroup {
    pub id: &'static str,
    pub label: &'static str,
    pub keys: &'static [&'static str],
    pub reason: &'static str,
}

/// The three proposed control-map extensions, excluded by name.
pub const EXCLUDED_GROUPS: &[ExcludedConfigGroup] = &[
    ExcludedConfigGroup {
        id: "module-switches",
        label: "Module enable and disable switches",
        keys: &["SWEEPROUTE_ENABLED_MODULES", "SWEEPROUTE_DISABLED_MODULES"],
        reason: EXCLUSION_REASON,
    },
    ExcludedConfigGroup {
        id: "limiter-parameters",
        label: "Rate limiter and creation wait parameters",
        keys: &[
            "CREATION_WAIT_MAX_SECS",
            "CREATION_WAIT_PER_KEY_CAP",
            "CREATION_WAIT_GLOBAL_CAP",
        ],
        reason: EXCLUSION_REASON,
    },
    ExcludedConfigGroup {
        id: "chain-rpc-endpoints",
        label: "Chain RPC endpoints",
        keys: &[
            "BASE_RPC_URL",
            "BASE_SEPOLIA_RPC_URL",
            "BSC_RPC_URL",
            "BSC_TESTNET_RPC_URL",
        ],
        reason: EXCLUSION_REASON,
    },
];

const SECRET_WRITE_REASON: &str =
    "Secret-bearing keys are never written through this surface; set them through the secret manager or the deployment environment.";

const NO_FILE_REASON: &str =
    "No configuration file is configured (CONFIG_FILE is unset), so there is no file to persist to; set values through the deployment environment.";

const ENV_OVERRIDE_REASON: &str =
    "This key is set in the environment, which overrides the configuration file at load; change it in the deployment environment.";

const PRESENCE_KEY_REASON: &str =
    "Presence alone enables this key, so it cannot be given a value here; add or remove it in the configuration file or the deployment environment directly.";

fn excluded_key(key: &str) -> bool {
    EXCLUDED_GROUPS
        .iter()
        .any(|group| group.keys.contains(&key))
}

fn secret_bearing(key: &str) -> bool {
    key.ends_with("_REF")
        || matches!(
            key,
            "SENTRY_DSN" | "SECRET_BACKUP_PASSPHRASE_FILE" | "SECRET_BACKUP_AGE_IDENTITY_FILE"
        )
}

fn group_of(key: &str) -> &'static str {
    if key.starts_with("FIAT_REGION_") {
        "fiat-regions"
    } else if secret_bearing(key)
        || key.starts_with("SECRET_")
        || key.starts_with("OPENBAO_")
        || key == "BAO_ADDR"
        || key == "VAULT_ADDR"
    {
        "secrets-and-provider"
    } else if key.starts_with("BACKUP_") {
        "backup"
    } else if key.starts_with("SHOPIFY_")
        || key.starts_with("GMAIL_")
        || key.starts_with("ONRAMP_")
        || key.starts_with("OFFRAMP_")
        || key.starts_with("WHOP_")
    {
        "integrations"
    } else if key.starts_with("OPERATOR_")
        || key.starts_with("CLOUD_")
        || key.starts_with("SIGNED_CONFIG_")
    {
        "operator-and-cloud"
    } else if key.starts_with("PLATFORM_")
        || key.starts_with("WATCHER_START_BLOCK_")
        || key.starts_with("BASE_")
        || key.starts_with("BSC_")
        || key == "INIT_CODE_HASH"
        || key == "MAINNET_ENABLED"
        || key == "CHAIN_PROOF_REFRESH_SECS"
    {
        "chains"
    } else if key.starts_with("BLACKLIST_") || key.starts_with("FEE_SWEEP_") {
        "risk-and-fees"
    } else if matches!(key, "TELEMETRY_ENABLED" | "OTLP_ENDPOINT" | "SENTRY_DSN") {
        "telemetry"
    } else if key.starts_with("SWEEP")
        || key.starts_with("WATCHER_")
        || key.starts_with("WEBHOOK_")
        || key.starts_with("ALERT_")
        || key.starts_with("STUCK_")
        || key.starts_with("RELAYER_")
    {
        "background-workers"
    } else {
        "server"
    }
}

fn kind_of(key: &str, value: Option<&serde_json::Value>) -> &'static str {
    match value {
        Some(serde_json::Value::Bool(_)) => "boolean",
        Some(serde_json::Value::Number(_)) => "integer",
        _ if BOOLEAN_RAW_KEYS.contains(&key) => "boolean",
        _ if NUMERIC_RAW_KEYS.split(' ').any(|name| name == key) => "integer",
        _ => "string",
    }
}

/// Why a key cannot be written, or `None` when it can. The checks
/// run in honesty order: the exclusions and the secret rule are
/// properties of the key itself; the file and environment checks
/// are properties of this deployment.
fn write_block_reason(key: &str, source: &str, file_configured: bool) -> Option<&'static str> {
    if secret_bearing(key) {
        return Some(SECRET_WRITE_REASON);
    }
    if key == "OPENBAO_SKIP_VERIFY" {
        return Some(PRESENCE_KEY_REASON);
    }
    if !file_configured {
        return Some(NO_FILE_REASON);
    }
    if source == "environment" {
        return Some(ENV_OVERRIDE_REASON);
    }
    None
}

/// One configuration key as the surface reports it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSurfaceEntry {
    pub key: String,
    pub group: &'static str,
    pub kind: &'static str,
    pub secret: bool,
    pub is_set: bool,
    /// The effective value, rendered as text. Always `None` for
    /// secret-bearing keys and for unset keys.
    pub value: Option<String>,
    /// `environment`, `file`, or `default`.
    pub source: &'static str,
    /// The value the configuration file carries when it differs
    /// from the effective value (the value the next boot would
    /// see if the environment did not override it). Never present
    /// for secret-bearing keys.
    pub pending_value: Option<String>,
    /// For secret-bearing keys only: whether the configuration
    /// file carries the key, stated as set state, never a value.
    pub pending_set: Option<bool>,
    /// The process snapshot is installed once at boot, so every
    /// value — read or written — takes effect at restart.
    pub applies_at: &'static str,
    pub writable: bool,
    pub write_blocked_reason: Option<&'static str>,
}

/// The full read surface: every key, plus the named exclusions.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSurfaceReport {
    /// The configuration file path when one is configured.
    pub config_file: Option<String>,
    pub entries: Vec<ConfigSurfaceEntry>,
    pub excluded_groups: &'static [ExcludedConfigGroup],
}

fn all_keys() -> impl Iterator<Item = &'static str> {
    ENV_KEYS
        .iter()
        .copied()
        .chain(FILE_ONLY_KEYS.iter().copied())
}

fn render_value(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Null => None,
        serde_json::Value::Bool(flag) => Some(flag.to_string()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

/// Build the report from a snapshot plus the source facts the
/// caller gathered (which keys the environment carries, which
/// values the file carries). Split from the gathering so tests
/// can state the facts directly.
fn build_report(
    cfg: &Config,
    env_keys: &[&str],
    file: Option<(&str, &BTreeMap<String, String>)>,
) -> Result<ConfigSurfaceReport, String> {
    let snapshot = serde_json::to_value(cfg)
        .map_err(|e| format!("cannot render the configuration snapshot: {e}"))?;
    let fields = snapshot
        .as_object()
        .ok_or_else(|| "configuration snapshot is not an object".to_string())?;
    let file_configured = file.is_some();
    let mut entries = Vec::new();
    for key in all_keys() {
        if excluded_key(key) {
            continue;
        }
        let field = key.to_lowercase();
        let raw = fields.get(&field);
        let value = raw.and_then(render_value);
        let secret = secret_bearing(key);
        let is_set = value.is_some();
        let in_env = env_keys.contains(&key);
        let in_file = file.is_some_and(|(_, values)| values.contains_key(&field));
        let source = if in_env {
            "environment"
        } else if in_file {
            "file"
        } else {
            "default"
        };
        let file_rendered = file.and_then(|(_, values)| values.get(&field));
        let pending_value = if secret {
            None
        } else {
            file_rendered
                .filter(|rendered| Some(*rendered) != value.as_ref())
                .cloned()
        };
        let pending_set = if secret && file_configured {
            Some(in_file)
        } else {
            None
        };
        let blocked = write_block_reason(key, source, file_configured);
        entries.push(ConfigSurfaceEntry {
            key: key.to_string(),
            group: group_of(key),
            kind: kind_of(key, raw),
            secret,
            is_set,
            value: if secret { None } else { value },
            source,
            pending_value,
            pending_set,
            applies_at: "restart",
            writable: blocked.is_none(),
            write_blocked_reason: blocked,
        });
    }
    Ok(ConfigSurfaceReport {
        config_file: file.map(|(path, _)| path.to_string()),
        entries,
        excluded_groups: EXCLUDED_GROUPS,
    })
}

/// The read surface over the live process snapshot.
pub fn config_surface_report() -> Result<ConfigSurfaceReport, String> {
    let env_keys: Vec<&str> = all_keys().filter(|key| env_present(key)).collect();
    let file = match super::config_file_path() {
        Some(path) => {
            let values = file_values(&path)?;
            Some((path.to_string_lossy().into_owned(), values))
        }
        None => None,
    };
    let file_ref = file.as_ref().map(|(path, values)| (path.as_str(), values));
    build_report(super::settings(), &env_keys, file_ref)
}

/// The result of a successful write: the written key's entry as
/// the next boot will see it (effective value from the validated
/// fresh load, pending value cleared).
#[derive(Debug)]
pub struct WriteOutcome {
    pub entry: ConfigSurfaceEntry,
}

/// Why a write failed, classified for the HTTP layer: an unknown
/// key is a 404, a refusal (excluded, secret-bearing, presence
/// key, environment override, no file) is a 409, a value the
/// merged load or the kind check rejects is a 400, and a file
/// failure is a 500.
#[derive(Debug)]
pub struct WriteError {
    pub kind: WriteErrorKind,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteErrorKind {
    UnknownKey,
    Refused,
    InvalidValue,
    Internal,
}

impl WriteError {
    fn new(kind: WriteErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Validate a proposed value against the key's kind before any
/// file is touched.
fn validate_value(key: &str, kind: &str, value: &str) -> Result<FileValue, WriteError> {
    if value.len() > 4096 {
        return Err(WriteError::new(
            WriteErrorKind::InvalidValue,
            "value is too long",
        ));
    }
    if STRICT_ENV_KEYS.contains(&key) {
        let number: i64 = value.trim().parse().map_err(|_| {
            WriteError::new(
                WriteErrorKind::InvalidValue,
                format!("{key} must be a whole number"),
            )
        })?;
        return Ok(FileValue::Integer(number));
    }
    if kind == "boolean" {
        // Only the one typed boolean field stores a TOML boolean;
        // the raw exact-`true` fields are strings in the file (the
        // config module's raw-field rule), so they store the text.
        return match (key, value) {
            ("ALLOW_DEV_DEFAULTS", "true") => Ok(FileValue::Boolean(true)),
            ("ALLOW_DEV_DEFAULTS", "false") => Ok(FileValue::Boolean(false)),
            (_, "true" | "false") => Ok(FileValue::Text(value.to_string())),
            _ => Err(WriteError::new(
                WriteErrorKind::InvalidValue,
                format!("{key} must be true or false"),
            )),
        };
    }
    if kind == "integer" {
        value.trim().parse::<i128>().map_err(|_| {
            WriteError::new(
                WriteErrorKind::InvalidValue,
                format!("{key} must be a whole number"),
            )
        })?;
    }
    Ok(FileValue::Text(value.to_string()))
}

/// The write path, stated against an explicit file so tests can
/// run it against a temporary file: kind validation, the file
/// edit through `toml_edit`, then the merged-load validation a
/// restart would run — a rejected load restores the file.
pub(crate) fn apply_write_at(
    path: &Path,
    key: &str,
    value: &str,
) -> Result<WriteOutcome, WriteError> {
    let internal = |message: String| WriteError::new(WriteErrorKind::Internal, message);
    judge_key(key)?;
    let file_values_now = file_values(path).map_err(internal)?;
    let env_keys: Vec<&str> = all_keys().filter(|k| env_present(k)).collect();
    let before = report_at(path, super::settings(), &env_keys, &file_values_now)?;
    let entry = find_entry(before, key)?;
    if let Some(reason) = entry.write_blocked_reason {
        return Err(WriteError::new(
            WriteErrorKind::Refused,
            format!("{key} is not writable: {reason}"),
        ));
    }
    let file_value = validate_value(key, entry.kind, value)?;
    let field = key.to_lowercase();
    let previous = write_key(path, &field, &file_value).map_err(internal)?;
    let Ok(fresh) = Config::load_with_file(path) else {
        let _ = restore(path, &previous);
        return Err(WriteError::new(
            WriteErrorKind::InvalidValue,
            "the new value was rejected by configuration validation; the configuration file was restored",
        ));
    };
    let after_values = file_values(path).map_err(internal)?;
    let entry = find_entry(report_at(path, &fresh, &env_keys, &after_values)?, key)?;
    Ok(WriteOutcome { entry })
}

/// Build the surface report for one snapshot against one file's
/// values, mapping build failures to the write error shape.
fn report_at(
    path: &Path,
    cfg: &Config,
    env_keys: &[&str],
    values: &BTreeMap<String, String>,
) -> Result<ConfigSurfaceReport, WriteError> {
    build_report(cfg, env_keys, Some((&path.to_string_lossy(), values)))
        .map_err(|message| WriteError::new(WriteErrorKind::Internal, message))
}

/// Pull one key's entry out of a report, or the unknown-key error.
fn find_entry(report: ConfigSurfaceReport, key: &str) -> Result<ConfigSurfaceEntry, WriteError> {
    report
        .entries
        .into_iter()
        .find(|entry| entry.key == key)
        .ok_or_else(|| {
            WriteError::new(
                WriteErrorKind::UnknownKey,
                format!("unknown configuration key: {key}"),
            )
        })
}

/// The first judgement every write passes: an excluded key is
/// refused with the exclusion reason, an unknown key is a 404,
/// and only a known, in-scope key proceeds.
fn judge_key(key: &str) -> Result<(), WriteError> {
    if excluded_key(key) {
        return Err(WriteError::new(
            WriteErrorKind::Refused,
            format!("{key} is not writable through this surface: {EXCLUSION_REASON}"),
        ));
    }
    if !all_keys().any(|candidate| candidate == key) {
        return Err(WriteError::new(
            WriteErrorKind::UnknownKey,
            format!("unknown configuration key: {key}"),
        ));
    }
    Ok(())
}

/// Write one key through the central path: the file the process
/// itself loads from, and no other. The key itself is judged
/// first — an excluded or unknown key is refused by name even on
/// a node with no configuration file, so the answer never
/// misreports why.
pub fn apply_config_write(key: &str, value: &str) -> Result<WriteOutcome, WriteError> {
    judge_key(key)?;
    let path = super::config_file_path()
        .ok_or_else(|| WriteError::new(WriteErrorKind::Refused, NO_FILE_REASON))?;
    apply_write_at(&path, key, value)
}

#[cfg(test)]
mod tests;
