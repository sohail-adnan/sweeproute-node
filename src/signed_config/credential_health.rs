//! Credential-health reporting to the deployed cloud Worker
//! (the credential-health reporting repoint).
//!
//! Before this packet the only writer of credential-health rows
//! was the shadow control plane's ingest (`POST
//! /operator/credential-health` on the shadow Worker, writing the
//! shadow D1 database): cloud PR 224 ported the read route
//! `GET /admin/credential-health` into the deployed Worker
//! (migration 0014, deployed D1) and named the writer remainder
//! explicitly, and cloud PR 225 ported the ingest itself into the
//! deployed Worker. The node, however, had no reporting code at
//! all, so the deployed table could only ever answer an empty
//! list. This module is the node's one reporting path, and it
//! points at the deployed Worker only: there is no shadow
//! destination anywhere in this module.
//!
//! Destination: the same central-config cloud endpoints the
//! signed-config sync already uses — `CLOUD_CONTROL_PLANE_URLS`,
//! parsed once by `crate::cloud::CloudFailoverClient` in `main`
//! and handed to the sync loop — with the deployed ingest path
//! appended. No new endpoint variable, no hard-coded URL, and no
//! direct environment read: the base URLs, the operator identity
//! and the rotation window all come from the central config
//! snapshot (`crate::config::settings`).
//!
//! Authentication: the existing operator key (`OPERATOR_KEY_ID`
//! plus `OPERATOR_KEY_SECRET_REF`, a `secret://file/<name>`
//! reference into the node secret manager), sent exactly as the
//! config sync sends it — `X-Operator-Key-Id` header plus the
//! bearer value fetched per report run from the secret manager.
//! The deployed ingest authorises that key for the
//! `heartbeat-write` scope through the cloud's Casbin policy, so
//! the key the operator uses for reporting must carry that scope
//! alongside `config-read`. The key value is never logged, never
//! stored, and travels only over the hardened endpoints
//! [`super::sync::validate_sync_endpoint`] already enforces for
//! the config-read key (HTTPS, or explicit loopback; redirects
//! refused by the shared client in the sync loop).
//!
//! Report content: metadata only, in the deployed ingest's wire
//! shape (`{operatorId, name, fingerprint, status, expiresAt}`,
//! unknown fields refused by the receiver). A report carries a
//! secret's name, the SHA-256 fingerprint of its value (computed
//! by the secret manager's own [`crate::secrets::fingerprint_of`]),
//! a health status and an optional expiry — never a value. An
//! entry whose value cannot be read (expired, corrupt or
//! unreadable) is NOT reported: the wire requires a real
//! fingerprint and the node never invents one. Such entries are
//! named in the node's own log only, by the caller of the sync
//! loop's warning, exactly like the rotation-due warning at
//! startup. Names longer than the receiver's 64-character limit
//! are likewise skipped and named, never truncated into a
//! different secret's name.

use secrecy::ExposeSecret;
use serde::Serialize;

use super::sync::validate_sync_endpoint;
use super::SignedConfigGate;
use crate::secrets::{fingerprint_of, SecretMetadata, SecretProvider, SecretRef};

/// The deployed cloud Worker's credential-health ingest path
/// (cloud PR 225). This is the node's only reporting destination.
pub(super) const CREDENTIAL_HEALTH_PATH: &str = "/operator/credential-health";

/// A secret expiring within this window reports `expiring`.
const EXPIRING_WINDOW_SECS: u64 = 30 * 86_400;

/// Health states of the deployed ingest's wire type (cloud
/// `CredentialHealthStatus`, ported from the shadow core type):
/// a closed lowercase set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum CredentialHealthStatus {
    Ok,
    Expiring,
    Expired,
    // The receiver's closed set also has `missing`, which this
    // node deliberately never sends: an unreadable secret has no
    // truthful fingerprint, so it is skipped instead of reported
    // (see the module header).
}

/// One credential-health report, in the deployed ingest's exact
/// wire shape. There is no field a secret value could occupy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CredentialHealthReport {
    operator_id: String,
    name: String,
    fingerprint: String,
    status: CredentialHealthStatus,
    expires_at: Option<u64>,
}

/// The health status for one readable secret, from its
/// secret-manager metadata only. An explicit expiry decides
/// first (`expired` at or past it, `expiring` inside the
/// window); without an expiry, a secret older than the central
/// rotation window (`SECRET_ROTATION_MAX_AGE_DAYS`) is
/// `expiring` — due for rotation — and anything else is `ok`.
fn status_for(
    meta: &SecretMetadata,
    now: u64,
    rotation_max_age_secs: u64,
) -> CredentialHealthStatus {
    if let Some(expires) = meta.expires_unix {
        if now >= expires {
            return CredentialHealthStatus::Expired;
        }
        if expires.saturating_sub(now) <= EXPIRING_WINDOW_SECS {
            return CredentialHealthStatus::Expiring;
        }
        return CredentialHealthStatus::Ok;
    }
    match meta.created_unix {
        Some(created) if now.saturating_sub(created) >= rotation_max_age_secs => {
            CredentialHealthStatus::Expiring
        }
        _ => CredentialHealthStatus::Ok,
    }
}

/// The receiver's validation, mirrored so the node never sends a
/// report the deployed ingest would refuse: non-empty operator
/// id, a name of 1–64 characters over `[A-Za-z0-9._-]`, and a
/// fingerprint that is exactly one lowercase SHA-256 hex digest.
fn report_is_valid(report: &CredentialHealthReport) -> bool {
    !report.operator_id.trim().is_empty()
        && !report.name.is_empty()
        && report.name.len() <= 64
        && report
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && report.fingerprint.len() == 64
        && report
            .fingerprint
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Builds the reports for every readable secret in the manager,
/// plus the names that were skipped (bad entries, over-long
/// names, unreadable values, invalid reports) so the caller can
/// name them in the log. Values pass through only as input to
/// the secret manager's fingerprint function; no value is
/// returned, stored or logged here.
pub(super) fn build_reports(
    provider: &dyn SecretProvider,
    operator_id: &str,
    now: u64,
    rotation_max_age_secs: u64,
) -> (Vec<CredentialHealthReport>, Vec<String>) {
    let mut skipped: Vec<String> = Vec::new();
    let Ok((names, bad)) = provider.list_entries() else {
        return (Vec::new(), vec!["<secret-directory>".to_string()]);
    };
    skipped.extend(bad);
    let mut reports = Vec::new();
    for name in names {
        let Ok(reference) = SecretRef::for_name(&name) else {
            skipped.push(name);
            continue;
        };
        let snapshot = provider
            .metadata(&reference)
            .and_then(|meta| provider.get(&reference).map(|value| (meta, value)));
        let Ok((meta, value)) = snapshot else {
            // Unreadable (including expired, which the provider
            // refuses to read): no truthful fingerprint exists,
            // so no report is sent for this name.
            skipped.push(name);
            continue;
        };
        let report = CredentialHealthReport {
            operator_id: operator_id.to_string(),
            name: name.clone(),
            fingerprint: fingerprint_of(value.expose_secret()),
            status: status_for(&meta, now, rotation_max_age_secs),
            expires_at: meta.expires_unix,
        };
        if report_is_valid(&report) {
            reports.push(report);
        } else {
            skipped.push(name);
        }
    }
    (reports, skipped)
}

impl SignedConfigGate {
    /// Reports this node's credential health once to the deployed
    /// cloud Worker, trying the central-config endpoints in
    /// failover order. Returns how many reports the deployed
    /// ingest accepted. A failure on every endpoint is an error
    /// naming no secret value and no key material; the caller
    /// logs it and the next sync tick retries — a cloud outage
    /// never blocks local operation or settlement.
    pub(super) async fn report_credential_health_once(
        &self,
        endpoints: &[String],
        http: &reqwest::Client,
        now: u64,
    ) -> Result<usize, String> {
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| "signed config gate is disabled".to_string())?;
        if endpoints.is_empty() {
            return Err("no cloud endpoints configured".to_string());
        }
        let Some(operator_key) = &inner.operator_key else {
            return Err(
                "operator key not configured: credential-health reporting requires a heartbeat-write operator key from the node secret manager"
                    .to_string(),
            );
        };
        let bearer = operator_key.bearer_secret()?;
        let operator_key_id = operator_key.key_id.clone();
        let settings = crate::config::settings();
        let rotation_max_age_secs = settings.secret_rotation_max_age_days.saturating_mul(86_400);
        let (reports, skipped) = build_reports(
            &*operator_key.provider,
            &inner.operator_id,
            now,
            rotation_max_age_secs,
        );
        if !skipped.is_empty() {
            tracing::warn!(
                skipped = ?skipped,
                "credential-health reports skipped for unreadable or unreportable secrets (names only)"
            );
        }
        if reports.is_empty() {
            return Ok(0);
        }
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
            let url = format!("{base}{CREDENTIAL_HEALTH_PATH}");
            let mut endpoint_err: Option<String> = None;
            for report in &reports {
                match http
                    .post(&url)
                    .header("x-operator-key-id", &operator_key_id)
                    .bearer_auth(bearer.expose_secret())
                    .json(report)
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => {}
                    Ok(resp) => {
                        endpoint_err = Some(format!("{base} returned HTTP {}", resp.status()));
                        break;
                    }
                    Err(e) => {
                        endpoint_err = Some(format!("{base} unreachable: {e}"));
                        break;
                    }
                }
            }
            match endpoint_err {
                None => return Ok(reports.len()),
                Some(e) => last_err = e,
            }
        }
        Err(last_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::FileSecretProvider;
    use secrecy::SecretString;
    use std::sync::Arc;

    fn temp_provider(tag: &str) -> (Arc<FileSecretProvider>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "sweeproute-credhealth-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let provider = FileSecretProvider::with_master_key(
            &dir,
            &SecretString::from("credential-health-test-master-key-32".to_string()),
        )
        .expect("test provider");
        (Arc::new(provider), dir)
    }

    #[test]
    fn c47_status_mapping_uses_expiry_then_rotation_age() {
        let none = SecretMetadata::default();
        assert_eq!(
            status_for(&none, 1_000, 90 * 86_400),
            CredentialHealthStatus::Ok
        );
        let old = SecretMetadata {
            created_unix: Some(0),
            expires_unix: None,
        };
        assert_eq!(
            status_for(&old, 90 * 86_400, 90 * 86_400),
            CredentialHealthStatus::Expiring
        );
        let expired = SecretMetadata {
            created_unix: Some(0),
            expires_unix: Some(500),
        };
        assert_eq!(
            status_for(&expired, 500, 90 * 86_400),
            CredentialHealthStatus::Expired
        );
        let soon = SecretMetadata {
            created_unix: Some(0),
            expires_unix: Some(500 + EXPIRING_WINDOW_SECS),
        };
        assert_eq!(
            status_for(&soon, 500, 90 * 86_400),
            CredentialHealthStatus::Expiring
        );
        let far = SecretMetadata {
            created_unix: Some(0),
            expires_unix: Some(500 + EXPIRING_WINDOW_SECS + 1),
        };
        assert_eq!(
            status_for(&far, 500, 90 * 86_400),
            CredentialHealthStatus::Ok
        );
    }

    #[test]
    fn c47_wire_shape_matches_the_deployed_ingest() {
        // The exact field names and status spelling the deployed
        // Worker parses (cloud PR 225, deny_unknown_fields): any
        // extra or renamed field would be refused there.
        let report = CredentialHealthReport {
            operator_id: "op-A".to_string(),
            name: "operator-cloud-key".to_string(),
            fingerprint: "a".repeat(64),
            status: CredentialHealthStatus::Expired,
            expires_at: None,
        };
        let wire = serde_json::to_value(&report).expect("serialise report");
        assert_eq!(
            wire,
            serde_json::json!({
                "operatorId": "op-A",
                "name": "operator-cloud-key",
                "fingerprint": "a".repeat(64),
                "status": "expired",
                "expiresAt": null,
            })
        );
        assert!(report_is_valid(&report));
        let mut bad = report.clone();
        bad.fingerprint = "not-a-digest".to_string();
        assert!(!report_is_valid(&bad));
        let mut long_name = report.clone();
        long_name.name = "n".repeat(65);
        assert!(!report_is_valid(&long_name));
    }

    /// One-shot POST server: captures full requests (head + body),
    /// answers the deployed ingest's success envelope.
    fn spawn_ingest_server(
        count: usize,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        std::thread::JoinHandle<()>,
    ) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ingest server");
        let addr = listener.local_addr().expect("server addr");
        let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&captured);
        let handle = std::thread::spawn(move || {
            for _ in 0..count {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                let total = loop {
                    let n = stream.read(&mut chunk).expect("read request");
                    if n == 0 {
                        break buf.len();
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(split) = text.find("\r\n\r\n") {
                        let len: usize = text[..split]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse().ok())
                            })
                            .unwrap_or(0);
                        if buf.len() >= split + 4 + len {
                            break split + 4 + len;
                        }
                    }
                };
                buf.truncate(total);
                sink.lock()
                    .expect("capture lock")
                    .push(String::from_utf8_lossy(&buf).to_string());
                let body = r#"{"status":"recorded","operatorId":"op-A","name":"x"}"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(response.as_bytes()).expect("respond");
            }
        });
        (format!("http://{addr}"), captured, handle)
    }

    #[tokio::test]
    async fn c47_reports_go_to_deployed_credential_health_path_with_operator_key() {
        let (provider, dir) = temp_provider("report");
        provider
            .put("operator-cloud-key", &SecretString::from("ab".repeat(32)))
            .expect("store operator key");
        provider
            .put(
                "alpha-key",
                &SecretString::from("alpha-value-123".to_string()),
            )
            .expect("store alpha");
        let auth = super::super::OperatorKeyAuth::new(
            "op-key-1".to_string(),
            SecretRef::parse("secret://file/operator-cloud-key").expect("secret ref"),
            provider,
        );
        let gate = SignedConfigGate::enabled_with_operator_key(
            "op-A",
            "cloud-key-1".to_string(),
            [7u8; 32],
            dir.join("signed-config.json"),
            Some(auth),
        );
        // Two stored secrets -> two reports to the one destination.
        let (base, captured, server) = spawn_ingest_server(2);
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(2))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("test http client");
        let sent = gate
            .report_credential_health_once(std::slice::from_ref(&base), &http, 1_000)
            .await
            .expect("report once");
        assert_eq!(sent, 2);
        server.join().expect("server thread");
        let requests = captured.lock().expect("captured lock").clone();
        assert_eq!(requests.len(), 2);
        let mut names = Vec::new();
        for request in &requests {
            let (head, body) = request.split_once("\r\n\r\n").expect("head/body split");
            let lower = head.to_ascii_lowercase();
            assert!(
                head.starts_with("POST /operator/credential-health "),
                "{head}"
            );
            assert!(lower.contains("x-operator-key-id: op-key-1"), "{head}");
            assert!(
                lower.contains(&format!("authorization: bearer {}", "ab".repeat(32))),
                "bearer <redacted> key missing"
            );
            let parsed: serde_json::Value = serde_json::from_str(body).expect("report json");
            assert_eq!(parsed["operatorId"], "op-A");
            assert_eq!(parsed["status"], "ok");
            assert_eq!(parsed["expiresAt"], serde_json::Value::Null);
            assert_eq!(
                parsed["fingerprint"].as_str().expect("fingerprint").len(),
                64
            );
            // The wire never carries a secret value.
            assert!(!body.contains("alpha-value-123"), "{body}");
            names.push(parsed["name"].as_str().expect("name").to_string());
        }
        names.sort();
        assert_eq!(names, vec!["alpha-key", "operator-cloud-key"]);
        // A non-HTTPS remote endpoint is refused before any key is
        // sent: the destination hardening is the sync path's own.
        let err = gate
            .report_credential_health_once(&["http://example.com".to_string()], &http, 1_000)
            .await
            .unwrap_err();
        assert!(err.contains("non-HTTPS"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn c47_build_reports_fingerprints_without_values() {
        let (provider, dir) = temp_provider("build");
        provider
            .put(
                "alpha-key",
                &SecretString::from("alpha-value-123".to_string()),
            )
            .expect("store alpha");
        provider
            .put(
                "beta-key",
                &SecretString::from("beta-value-456".to_string()),
            )
            .expect("store beta");
        let (reports, skipped) = build_reports(&*provider, "op-A", 1_000, 90 * 86_400);
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(reports.len(), 2);
        let alpha = reports
            .iter()
            .find(|r| r.name == "alpha-key")
            .expect("alpha report");
        assert_eq!(alpha.operator_id, "op-A");
        assert_eq!(alpha.fingerprint, fingerprint_of("alpha-value-123"));
        assert_eq!(alpha.status, CredentialHealthStatus::Ok);
        assert_eq!(alpha.expires_at, None);
        // No report field can carry a value: the serialised wire
        // contains fingerprints and names only.
        let wire = serde_json::to_string(&reports).expect("serialise reports");
        assert!(!wire.contains("alpha-value-123"), "{wire}");
        assert!(!wire.contains("beta-value-456"), "{wire}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
