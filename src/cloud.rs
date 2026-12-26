//! Multi-cloud control-plane failover client (`cloudflare -> aws -> azure`).
//! If all clouds are temporarily unreachable, local node operations continue gracefully
//! and on-chain sweeping remains 100% permissionless.

use std::time::Duration;

use serde::Serialize;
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
        let endpoints: Vec<String> = csv
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('/').to_string())
            .collect();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .pool_max_idle_per_host(4)
            .build()
            .expect("reqwest client build");
        Self { endpoints, http }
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

    #[allow(dead_code)]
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
