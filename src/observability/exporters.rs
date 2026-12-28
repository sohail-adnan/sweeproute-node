//! Export boundaries for observability.
//!
//! - [`QuotaGuard`] is the single shared budget check. It is wired into
//!   the `/metrics` handler and the system-metrics collector in
//!   `crate::api` / `crate::observability::collect_system_metrics`:
//!   every render/record consumes quota first and is refused once the
//!   budget is exhausted.
//! - The Prometheus recorder is installed exactly once and renders real
//!   recorded metrics. There is no stub body and no unauthenticated
//!   route: `crate::api` mounts `/metrics` only behind its session
//!   `require_auth` check.
//! - OTLP export is not implemented: no OTLP exporter crate is in this
//!   build, so [`init_otlp_exporter`] fails closed with that reason
//!   instead of pretending to export.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tokio::sync::mpsc;

/// Per-sink budget guard (monthly events / bytes). A zero budget means
/// unlimited for that dimension. Counters only ever move forward until
/// [`QuotaGuard::reset_monthly`].
#[derive(Debug)]
pub struct QuotaGuard {
    monthly_events_budget: u64,
    monthly_bytes_budget: u64,
    current_month_events: Arc<AtomicU64>,
    current_month_bytes: Arc<AtomicU64>,
}

impl QuotaGuard {
    #[must_use]
    pub fn new(monthly_events: u64, monthly_bytes: u64) -> Self {
        Self {
            monthly_events_budget: monthly_events,
            monthly_bytes_budget: monthly_bytes,
            current_month_events: Arc::new(AtomicU64::new(0)),
            current_month_bytes: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Consume one event and `bytes` bytes if both budgets allow it.
    pub fn check(&self, bytes: u64) -> bool {
        if self.monthly_events_budget > 0
            && self.current_month_events.fetch_add(1, Ordering::SeqCst)
                >= self.monthly_events_budget
        {
            return false;
        }
        if self.monthly_bytes_budget > 0
            && self.current_month_bytes.fetch_add(bytes, Ordering::SeqCst)
                >= self.monthly_bytes_budget
        {
            return false;
        }
        true
    }

    pub fn reset_monthly(&self) {
        self.current_month_events.store(0, Ordering::SeqCst);
        self.current_month_bytes.store(0, Ordering::SeqCst);
    }
}

impl Default for QuotaGuard {
    /// Grafana Cloud free-tier scale defaults (10k events, 50 GiB).
    fn default() -> Self {
        Self::new(10_000, 50 * 1024 * 1024 * 1024)
    }
}

/// Bounded channel queue: `try_send` never blocks and drops (counted)
/// when full, so a stalled consumer cannot grow memory without bound.
#[derive(Debug)]
pub struct BoundedQueue<T> {
    sender: mpsc::Sender<T>,
    receiver: mpsc::Receiver<T>,
    dropped_count: Arc<AtomicU64>,
    capacity: usize,
}

impl<T> BoundedQueue<T> {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let (sender, receiver) = mpsc::channel(capacity);
        Self {
            sender,
            receiver,
            dropped_count: Arc::new(AtomicU64::new(0)),
            capacity,
        }
    }

    /// Returns true if queued, false if dropped because the queue is full.
    pub fn try_send(&self, value: T) -> bool {
        match self.sender.try_send(value) {
            Ok(()) => true,
            Err(_) => {
                self.dropped_count.fetch_add(1, Ordering::SeqCst);
                false
            }
        }
    }

    pub async fn recv(&mut self) -> Option<T> {
        self.receiver.recv().await
    }

    #[must_use]
    pub fn dropped_count(&self) -> u64 {
        self.dropped_count.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

/// OTLP export is not available in this build. Fails closed with the
/// exact reason rather than reporting a fake success.
pub fn init_otlp_exporter(config: &crate::observability::TelemetryConfig) -> Result<(), String> {
    if !config.export_enabled() {
        return Err("OTLP export disabled: telemetry opt-in or endpoint missing".to_string());
    }
    Err(
        "OTLP exporter not implemented: no opentelemetry-otlp exporter is compiled into this build"
            .to_string(),
    )
}

#[cfg(feature = "telemetry-export")]
mod prometheus {
    use std::sync::OnceLock;

    use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};

    static HANDLE: OnceLock<PrometheusHandle> = OnceLock::new();

    /// Install the Prometheus recorder exactly once and return its
    /// render handle. Later calls return the same handle.
    pub fn handle() -> Result<&'static PrometheusHandle, String> {
        if let Some(handle) = HANDLE.get() {
            return Ok(handle);
        }
        let handle = PrometheusBuilder::new()
            .install_recorder()
            .map_err(|e| format!("prometheus recorder install failed: {e}"))?;
        let _ = HANDLE.set(handle);
        HANDLE
            .get()
            .ok_or_else(|| "prometheus recorder unavailable".to_string())
    }

    /// Render the real recorded metrics in Prometheus text format.
    pub fn render() -> Result<String, String> {
        Ok(handle()?.render())
    }
}

#[cfg(feature = "telemetry-export")]
pub use prometheus::{handle as prometheus_handle, render as render_prometheus};

/// The one shared quota guard for this process: the `/metrics`
/// handler and the system-metrics collector both charge it, so the
/// budget cannot be bypassed by using the other path.
#[cfg(feature = "telemetry-export")]
pub fn shared_quota() -> &'static QuotaGuard {
    static QUOTA: std::sync::OnceLock<QuotaGuard> = std::sync::OnceLock::new();
    QUOTA.get_or_init(QuotaGuard::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_guard_event_budget() {
        let guard = QuotaGuard::new(2, 0);
        assert!(guard.check(0));
        assert!(guard.check(0));
        assert!(!guard.check(0));
        guard.reset_monthly();
        assert!(guard.check(0));
    }

    #[test]
    fn quota_guard_byte_budget() {
        let guard = QuotaGuard::new(0, 1000);
        assert!(guard.check(500));
        assert!(guard.check(500));
        assert!(!guard.check(1));
    }

    #[tokio::test]
    async fn bounded_queue_drops_when_full() {
        let mut queue = BoundedQueue::new(2);
        assert!(queue.try_send("first"));
        assert!(queue.try_send("second"));
        assert!(!queue.try_send("third"));
        assert_eq!(queue.dropped_count(), 1);
        assert_eq!(queue.recv().await, Some("first"));
        assert_eq!(queue.capacity(), 2);
    }

    #[test]
    fn otlp_exporter_fails_closed() {
        let config = crate::observability::TelemetryConfig {
            telemetry_enabled: true,
            otlp_endpoint: Some("https://example.invalid".to_string()),
            sentry_dsn: None,
        };
        let err = init_otlp_exporter(&config).expect_err("otlp must not fake success");
        assert!(err.contains("not implemented"), "{err}");
    }
}
