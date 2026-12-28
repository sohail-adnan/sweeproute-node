//! RED metric recording helpers.
//!
//! With `telemetry-export`, these record into the `metrics` registry
//! that the Prometheus handle in `exporters` renders. Without it, they
//! are explicit no-ops (the module itself is only compiled with the
//! default-off `observability` feature). Labels are limited to method
//! and status class: raw paths and ids would leak merchant/invoice
//! identifiers and explode label cardinality.

pub mod names {
    pub const HTTP_REQUESTS_TOTAL: &str = "http_requests_total";
    pub const HTTP_REQUEST_DURATION_SECONDS: &str = "http_request_duration_seconds";
    pub const DISK_USAGE_PERCENT: &str = "disk_usage_percent";
    pub const MEMORY_USAGE_PERCENT: &str = "memory_usage_percent";
}

#[cfg(feature = "telemetry-export")]
pub fn record_http(method: &str, status: u16, duration: std::time::Duration) {
    let status_class = match status {
        200..=299 => "2xx",
        300..=399 => "3xx",
        400..=499 => "4xx",
        _ => "5xx",
    };
    metrics::counter!(
        names::HTTP_REQUESTS_TOTAL,
        "method" => method.to_string(),
        "status_class" => status_class,
    )
    .increment(1);
    metrics::histogram!(
        names::HTTP_REQUEST_DURATION_SECONDS,
        "method" => method.to_string(),
        "status_class" => status_class,
    )
    .record(duration.as_secs_f64());
}

#[cfg(not(feature = "telemetry-export"))]
pub fn record_http(_method: &str, _status: u16, _duration: std::time::Duration) {}

#[cfg(feature = "telemetry-export")]
pub fn record_gauge(name: &'static str, value: f64) {
    metrics::gauge!(name).set(value);
}

#[cfg(not(feature = "telemetry-export"))]
pub fn record_gauge(_name: &'static str, _value: f64) {}
