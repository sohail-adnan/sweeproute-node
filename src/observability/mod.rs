//! Node observability: correlation ids, redacted defect fingerprints,
//! opt-in telemetry config, and (behind `telemetry-export`) a real
//! Prometheus metrics endpoint.
//!
//! Default OFF: this module is compiled only with `--features
//! observability`, which is not in the default feature set. Remote
//! export additionally requires the operator to set
//! `TELEMETRY_ENABLED=true` and an endpoint; nothing is sent otherwise.
//!
//! Redaction rule: only version, feature flags, fingerprints, latency
//! buckets, health booleans, queue depth and disk/memory percentages may
//! leave the node. Never secrets, PII, merchant/invoice content,
//! addresses, amounts, or panic messages (which can embed any of those).

use serde::{Deserialize, Serialize};
use tracing::{info, warn};

pub mod exporters;
pub mod metrics;

/// Correlation ID for request tracing; stored in spans and logs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CorrelationId(pub String);

impl CorrelationId {
    #[must_use]
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }

    #[must_use]
    pub fn from_string(s: String) -> Self {
        Self(s)
    }
}

impl Default for CorrelationId {
    fn default() -> Self {
        Self::new()
    }
}

/// Telemetry configuration from environment. Telemetry is opt-in:
/// `telemetry_enabled` defaults to false and requires the exact value
/// `true` in `TELEMETRY_ENABLED`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryConfig {
    pub telemetry_enabled: bool,
    pub otlp_endpoint: Option<String>,
    pub sentry_dsn: Option<String>,
}

impl TelemetryConfig {
    /// Built from the central configuration snapshot: the
    /// `TELEMETRY_ENABLED` / `OTLP_ENDPOINT` / `SENTRY_DSN`
    /// settings are declared once in `config`.
    #[must_use]
    pub fn from_config(config: &crate::config::Config) -> Self {
        let telemetry_enabled = config.telemetry_enabled();
        if telemetry_enabled {
            warn!("telemetry enabled by operator opt-in (TELEMETRY_ENABLED=true)");
        }
        Self {
            telemetry_enabled,
            otlp_endpoint: config.otlp_endpoint.clone(),
            sentry_dsn: config.sentry_dsn.clone(),
        }
    }

    /// Remote export proceeds only with explicit opt-in AND an endpoint.
    #[must_use]
    pub fn export_enabled(&self) -> bool {
        self.telemetry_enabled && self.otlp_endpoint.is_some()
    }
}

/// Keys allowed to leave the node in telemetry/defect payloads.
#[must_use]
pub fn is_export_allowed(key: &str) -> bool {
    matches!(
        key,
        "version"
            | "feature_flags"
            | "fingerprint"
            | "latency_buckets"
            | "health_booleans"
            | "queue_depth"
            | "disk_percent"
            | "memory_percent"
    )
}

/// Redact a Sentry DSN for logging: scheme and host only. The key,
/// project id and any credentials are never returned.
#[must_use]
pub fn redact_dsn(dsn: &str) -> String {
    let Some((scheme, rest)) = dsn.split_once("://") else {
        return "[malformed]".to_string();
    };
    if scheme.is_empty() || rest.is_empty() {
        return "[malformed]".to_string();
    }
    let authority = rest.split('/').next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    if host.is_empty() {
        return "[malformed]".to_string();
    }
    format!("{scheme}://{host}")
}

/// Redact an endpoint URL for logging: scheme and host only.
#[must_use]
pub fn redact_endpoint(endpoint: &str) -> String {
    redact_dsn(endpoint)
}

/// Stable panic fingerprint from location + version only. The panic
/// message is deliberately excluded: it can contain secrets or PII.
#[must_use]
pub fn panic_fingerprint(location: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(location.unwrap_or("unknown").as_bytes());
    hasher.update(env!("CARGO_PKG_VERSION").as_bytes());
    hex::encode(hasher.finalize())
}

#[must_use]
pub fn compiled_feature_flags() -> Vec<String> {
    let mut flags = vec!["observability".to_string()];
    #[cfg(feature = "telemetry-export")]
    flags.push("telemetry-export".to_string());
    #[cfg(feature = "sentry")]
    flags.push("sentry".to_string());
    flags
}

/// Disk usage percentage via sysinfo (first non-empty disk).
#[must_use]
pub fn disk_usage_percent() -> f64 {
    use sysinfo::Disks;
    let disks = Disks::new_with_refreshed_list();
    for disk in disks.iter() {
        let total = disk.total_space();
        if total > 0 {
            return 100.0 * (1.0 - (disk.available_space() as f64 / total as f64));
        }
    }
    0.0
}

/// Memory usage percentage via sysinfo.
#[must_use]
pub fn memory_usage_percent() -> f64 {
    use sysinfo::System;
    let mut sys = System::new();
    sys.refresh_memory();
    if sys.total_memory() > 0 {
        100.0 * (sys.used_memory() as f64 / sys.total_memory() as f64)
    } else {
        0.0
    }
}

/// Initialize observability. Returns the Sentry guard when the `sentry`
/// feature is on and a DSN is configured; the caller MUST keep the
/// guard alive for the life of the process (dropping it flushes and
/// closes the Sentry client). Without `sentry`, returns `None`.
///
/// OTLP export is NOT initialized here: there is no OTLP exporter
/// dependency in this build, so no remote export is claimed. See
/// `exporters::init_otlp_exporter`, which fails closed.
#[cfg(feature = "sentry")]
pub fn init_observability(config: &TelemetryConfig) -> Option<sentry::ClientInitGuard> {
    let guard = config.sentry_dsn.as_ref().map(|dsn| {
        info!(dsn = %redact_dsn(dsn), "sentry initialized");
        sentry::init((
            dsn.as_str(),
            sentry::ClientOptions {
                auto_session_tracking: false,
                ..Default::default()
            },
        ))
    });
    if guard.is_none() {
        info!("observability initialized (no sentry dsn configured)");
    }
    install_panic_hook();
    guard
}

#[cfg(not(feature = "sentry"))]
pub fn init_observability(_config: &TelemetryConfig) -> Option<()> {
    info!("observability initialized (sentry feature off)");
    install_panic_hook();
    None
}

/// Panic hook: logs only the redacted fingerprint, version, feature
/// flags and location. The panic message is never logged or written.
fn install_panic_hook() {
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()));
        let fingerprint = panic_fingerprint(location.as_deref());
        tracing::error!(
            fingerprint = %fingerprint,
            version = env!("CARGO_PKG_VERSION"),
            feature_flags = ?compiled_feature_flags(),
            location = ?location,
            "panic defect report (message redacted)"
        );
        original_hook(info);
    }));
}

/// Periodically record disk/memory gauges. Every record passes the
/// shared quota guard; when the quota is exhausted recording stops
/// instead of exporting without bound. Queue depths are NOT recorded
/// here: no real queue-depth source is wired, and a fabricated zero
/// would be a fake metric.
#[cfg(feature = "telemetry-export")]
pub async fn collect_system_metrics(quota: &'static exporters::QuotaGuard) {
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
    loop {
        interval.tick().await;
        if !quota.check(0) {
            warn!("system metrics recording stopped: quota exceeded");
            return;
        }
        metrics::record_gauge(metrics::names::DISK_USAGE_PERCENT, disk_usage_percent());
        metrics::record_gauge(metrics::names::MEMORY_USAGE_PERCENT, memory_usage_percent());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correlation_id_new_is_uuid() {
        assert!(uuid::Uuid::parse_str(&CorrelationId::new().0).is_ok());
    }

    #[test]
    fn redact_dsn_keeps_only_scheme_and_host() {
        let redacted = redact_dsn("https://abc123:def456@o123456.ingest.sentry.io/678901");
        assert_eq!(redacted, "https://o123456.ingest.sentry.io");
        assert!(!redacted.contains("abc123"));
        assert!(!redacted.contains("def456"));
        assert!(!redacted.contains("678901"));
    }

    #[test]
    fn redact_dsn_rejects_malformed() {
        assert_eq!(redact_dsn(""), "[malformed]");
        assert_eq!(redact_dsn("not-a-url"), "[malformed]");
    }

    #[test]
    fn export_allowlist_blocks_secrets_and_pii() {
        for blocked in [
            "api_key",
            "secret",
            "password",
            "token",
            "private_key",
            "merchant_id",
            "customer_email",
            "invoice_id",
            "payment_amount",
            "wallet_address",
        ] {
            assert!(!is_export_allowed(blocked), "{blocked} must be blocked");
        }
        for allowed in [
            "version",
            "feature_flags",
            "fingerprint",
            "latency_buckets",
            "health_booleans",
            "queue_depth",
            "disk_percent",
            "memory_percent",
        ] {
            assert!(is_export_allowed(allowed), "{allowed} must be allowed");
        }
    }

    #[test]
    fn fingerprint_is_stable_per_location_and_message_free() {
        assert_eq!(
            panic_fingerprint(Some("src/lib.rs:42")),
            panic_fingerprint(Some("src/lib.rs:42"))
        );
        assert_ne!(
            panic_fingerprint(Some("src/lib.rs:42")),
            panic_fingerprint(Some("src/lib.rs:99"))
        );
    }

    #[test]
    fn telemetry_defaults_off() {
        let config = TelemetryConfig {
            telemetry_enabled: false,
            otlp_endpoint: Some("https://example.invalid".to_string()),
            sentry_dsn: None,
        };
        assert!(!config.export_enabled());
    }
}
