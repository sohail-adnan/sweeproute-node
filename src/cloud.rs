//! Multi-cloud control-plane failover client (`cloudflare -> aws -> azure`).
//! If all clouds are temporarily unreachable, local node operations continue gracefully
//! and on-chain sweeping remains 100% permissionless.

use std::time::Duration;

use serde::Serialize;
#[cfg(test)]
use serde_json::Value;

#[derive(Clone)]
pub struct CloudFailoverClient {
    endpoints: Vec<String>,
    http: reqwest::Client,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudStatus {
    pub active_endpoint: Option<String>,
    pub endpoints: Vec<String>,
    pub healthy: bool,
    pub mode: &'static str,
}

impl CloudFailoverClient {
    pub fn from_csv(csv: &str) -> Self {
        let mut seen = std::collections::HashSet::new();
        let endpoints: Vec<String> = csv
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .filter(|s| seen.insert(s.clone()))
            .collect();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .pool_max_idle_per_host(4)
            .build()
            .expect("reqwest client build");
        Self { endpoints, http }
    }

    /// The parsed failover endpoints, in order. Shared so every
    /// cloud consumer parses `CLOUD_CONTROL_PLANE_URLS` one way.
    #[must_use]
    pub fn endpoints(&self) -> &[String] {
        &self.endpoints
    }

    pub async fn probe(&self) -> CloudStatus {
        for ep in &self.endpoints {
            let url = format!("{ep}/health");
            if let Ok(resp) = self.http.get(&url).send().await {
                if resp.status().is_success() {
                    return CloudStatus {
                        active_endpoint: Some(ep.clone()),
                        endpoints: self.endpoints.clone(),
                        healthy: true,
                        mode: "connected",
                    };
                }
            }
        }
        CloudStatus {
            active_endpoint: None,
            endpoints: self.endpoints.clone(),
            healthy: false,
            mode: if self.endpoints.is_empty() {
                "standalone"
            } else {
                "degraded_offline"
            },
        }
    }

    #[cfg(test)]
    pub async fn post_json_failover(
        &self,
        path: &str,
        body: &Value,
    ) -> Result<(String, Value), String> {
        let mut last_err = "no cloud endpoints configured".to_string();
        for ep in &self.endpoints {
            let url = format!("{ep}{path}");
            match self.http.post(&url).json(body).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let parsed: Value = resp
                        .json()
                        .await
                        .map_err(|e| format!("invalid json from {ep}: {e}"))?;
                    return Ok((ep.clone(), parsed));
                }
                Ok(resp) => last_err = format!("{ep} returned HTTP {}", resp.status()),
                Err(e) => last_err = format!("{ep} unreachable: {e}"),
            }
        }
        Err(last_err)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_csv_trims_and_strips_trailing_slashes() {
        let client = CloudFailoverClient::from_csv(" https://a.example/ , ,https://b.example ");
        assert_eq!(
            client.endpoints,
            vec!["https://a.example", "https://b.example"]
        );
        assert!(CloudFailoverClient::from_csv("").endpoints.is_empty());
    }

    #[test]
    fn from_csv_deduplicates_duplicates_preserving_order() {
        // Test that duplicates (including trailing-slash variants) are removed
        let client = CloudFailoverClient::from_csv(
            "https://a.example/, https://a.example, https://a.example/",
        );
        assert_eq!(client.endpoints, vec!["https://a.example"]);

        // Test with multiple duplicates in different forms
        let client = CloudFailoverClient::from_csv(
            "https://a.example/, https://b.example, https://a.example, https://b.example/",
        );
        assert_eq!(
            client.endpoints,
            vec!["https://a.example", "https://b.example"]
        );

        // Test preservation of order - first occurrence should be kept
        let client = CloudFailoverClient::from_csv(
            "https://b.example, https://a.example/, https://a.example",
        );
        assert_eq!(
            client.endpoints,
            vec!["https://b.example", "https://a.example"]
        );

        // A bare slash is not an endpoint and must not survive as "".
        let client = CloudFailoverClient::from_csv("/, https://a.example/, //");
        assert_eq!(client.endpoints, vec!["https://a.example"]);
    }

    #[tokio::test]
    async fn probe_standalone_when_no_endpoints() {
        let status = CloudFailoverClient::from_csv("").probe().await;
        assert!(!status.healthy);
        assert_eq!(status.mode, "standalone");
        assert!(status.active_endpoint.is_none());
    }

    #[tokio::test]
    async fn probe_degraded_when_endpoints_unreachable() {
        let client = CloudFailoverClient::from_csv("http://127.0.0.1:9");
        let status = client.probe().await;
        assert!(!status.healthy);
        assert_eq!(status.mode, "degraded_offline");
        let err = client
            .post_json_failover("/x", &serde_json::json!({}))
            .await
            .unwrap_err();
        assert!(err.contains("unreachable"), "{err}");
    }
}
