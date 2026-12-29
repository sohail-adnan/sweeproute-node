//! Webhook URL SSRF policy adapter (core, always compiled).
//!
//! Project creation validates webhook URLs even when the webhook
//! worker module is compiled out, so this adapter is core code, not
//! part of the webhook module. Pure policy lives in sweeproute-core;
//! this only maps the node env opt-in onto the core validator.

use sweeproute_core::ssrf::validate_webhook_url_with_policy;

pub fn allow_insecure_http_webhooks() -> bool {
    crate::config::settings().allow_insecure_http_webhooks()
}

/// Validates a webhook URL against SSRF, credentials-in-URL, and
/// cleartext HTTP (unless explicitly opted in).
pub fn is_safe_webhook_url(raw: &str) -> bool {
    is_safe_webhook_url_with_policy(raw, allow_insecure_http_webhooks())
}

pub fn is_safe_webhook_url_with_policy(raw: &str, allow_http: bool) -> bool {
    validate_webhook_url_with_policy(raw, allow_http).is_ok()
}
