//! Health/status response shaping (CONTRACTS.md C15).
//!
//! Public health must disclose nothing about internal topology: no
//! service/version, worker, database, cache, custody, chain, or
//! internal-URL detail. Component detail is for authenticated sessions
//! only, and supplied-but-invalid credentials are rejected rather than
//! silently downgraded to the public body.

use serde_json::{json, Value};

/// What a health request is entitled to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthAccess {
    /// No credentials supplied: minimal public body.
    Public,
    /// Valid session: component detail.
    Detailed,
    /// Credentials supplied but invalid: reject, never downgrade.
    Reject,
}

pub fn health_access(has_credentials: bool, credentials_valid: bool) -> HealthAccess {
    match (has_credentials, credentials_valid) {
        (false, _) => HealthAccess::Public,
        (true, true) => HealthAccess::Detailed,
        (true, false) => HealthAccess::Reject,
    }
}

/// The entire unauthenticated health body: status and nothing else.
pub fn public_health_body(db_ok: bool) -> Value {
    if db_ok {
        json!({ "status": "ok" })
    } else {
        json!({ "status": "unavailable" })
    }
}

/// Authenticated component detail. Still no service/version or URLs.
pub fn detailed_health_body(db_ok: bool, valkey_ok: bool, chains: &[u64]) -> Value {
    let mut chains: Vec<u64> = chains.to_vec();
    chains.sort_unstable();
    json!({
        "status": if db_ok { "ok" } else { "unavailable" },
        "postgres": db_ok,
        "valkey": valkey_ok,
        "custody": "none",
        "chains": chains,
    })
}

#[cfg(test)]
mod tests {
    use super::{detailed_health_body, health_access, public_health_body, HealthAccess};
    use serde_json::json;

    #[test]
    fn test_health_unauthenticated_body_is_minimal() {
        assert_eq!(public_health_body(true), json!({ "status": "ok" }));
        assert_eq!(
            public_health_body(false),
            json!({ "status": "unavailable" })
        );
        let body = public_health_body(true).to_string();
        for leaked in [
            "service", "version", "worker", "postgres", "valkey", "custody", "chains", "http",
        ] {
            assert!(
                !body.contains(leaked),
                "public health leaks {leaked}: {body}"
            );
        }
    }

    #[test]
    fn test_health_detail_requires_valid_session() {
        assert_eq!(health_access(false, false), HealthAccess::Public);
        assert_eq!(health_access(true, true), HealthAccess::Detailed);
        assert_eq!(health_access(true, false), HealthAccess::Reject);

        let detail = detailed_health_body(true, true, &[84532, 97]);
        assert_eq!(detail["status"], "ok");
        assert_eq!(detail["postgres"], true);
        assert_eq!(detail["valkey"], true);
        assert_eq!(detail["chains"], json!([97, 84532]));
        assert!(detail.get("service").is_none());
        assert!(detail.get("version").is_none());

        let degraded = detailed_health_body(false, false, &[]);
        assert_eq!(degraded["status"], "unavailable");
        assert_eq!(degraded["postgres"], false);
    }

    #[test]
    fn test_health_detail_has_no_valkey_component() {
        // C26.E2: no ping-only cache component is reported, ever.
        let detail = detailed_health_body(true, true, &[84532]);
        assert!(detail.get("valkey").is_none(), "detail: {detail}");
        assert_eq!(detail["postgres"], true);
        assert_eq!(detail["custody"], "none");
    }
}
