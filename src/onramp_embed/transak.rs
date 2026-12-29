//! Transak adapter for the embedded on-ramp (feature
//! `onramp-embed`). Transak is the primary provider from the
//! packet's provider scout: it is the only candidate that met
//! every hard requirement with a self-serve staging environment —
//! server-created sessions, the destination wallet locked by
//! parameter (`walletAddress` + `disableWalletAddressForm`),
//! USDC on Base and USDT on BSC at the exact shared-core contract
//! pins, and `partnerOrderId` correlation in webhooks.
//!
//! Integration shape (Transak's published partner API):
//! - `POST /partners/api/v2/refresh-token` with the API key mints
//!   a short-lived access token. A fresh token is minted per call;
//!   tokens are never cached or stored (the cache rule).
//! - `POST /api/v2/auth/session` with the widget parameters
//!   returns a single-use widget URL (about five minutes of
//!   validity). The widget is rendered inside our checkout; the
//!   payer's card and KYC never touch this node.
//! - Order webhooks carry the order under `webhookData`.
//!   Verification follows Transak's published schemes: an
//!   HMAC-SHA256 hex signature (header `x-transak-signature`)
//!   over the raw body, or — the current documented scheme — an
//!   HS256 JWT in the body's `data` field signed with the partner
//!   secret. Both are keyed by the configured webhook-secret
//!   reference and compared in constant time via the `hmac`
//!   crate. The exact scheme in force must be re-confirmed in the
//!   partner dashboard when the live account is created; a
//!   webhook that verifies under neither scheme is refused, and
//!   even a verified webhook only ever marks a session
//!   `provider_settled` — the watcher confirms delivery on chain.
//!
//! Sandbox only: construction refuses a production-looking API
//! host. There is no code path in this build that can call
//! Transak production.
//!
//! Library-first: `reqwest` + `serde_json` for HTTP/JSON,
//! `hmac`/`sha2` for signatures, `base64` for the JWT parts,
//! `rust_decimal` for amounts. Hand-rolled remainder: the status
//! vocabulary mapping below — Transak's own words, no library
//! carries them.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use hmac::{Hmac, Mac};
use rust_decimal::Decimal;
use serde_json::{json, Value};
use sha2::Sha256;

use crate::exchange_conversion::SecretResolver;

use super::{
    CreateSessionRequest, CreatedSession, OnrampEnvironment, OnrampError, OnrampFuture,
    OnrampProvider, ProviderOrder, ProviderOrderStatus,
};

pub const PROVIDER_ID: &str = "transak";

/// Transak's public staging API host — the only default this
/// build has. The staging widget host is
/// `https://global-stg.transak.com`; session responses carry the
/// full widget URL, so no widget host is configured here.
const STAGING_API_BASE: &str = "https://api-stg.transak.com";

/// Widget URLs are single-use and short-lived (about five
/// minutes per Transak's session documentation).
const WIDGET_TTL_SECS: i64 = 300;

type HmacSha256 = Hmac<Sha256>;

pub struct TransakClient {
    http: reqwest::Client,
    api_base_url: String,
    api_key_ref: String,
    webhook_secret_ref: String,
    referrer_domain: String,
    resolver: Arc<dyn SecretResolver>,
    environment: OnrampEnvironment,
}

impl TransakClient {
    /// Build from central config. Every credential must arrive as
    /// a `secret://` reference; anything else is refused here,
    /// before any network call exists.
    pub fn from_config(
        cfg: &crate::config::Config,
        resolver: Arc<dyn SecretResolver>,
    ) -> Result<Self, OnrampError> {
        let api_key_ref = cfg
            .onramp_api_key_ref
            .clone()
            .filter(|value| value.starts_with("secret://"))
            .ok_or_else(|| {
                OnrampError::Config("onramp_api_key_ref must be a secret:// reference".to_string())
            })?;
        let webhook_secret_ref = cfg
            .onramp_webhook_secret_ref
            .clone()
            .filter(|value| value.starts_with("secret://"))
            .ok_or_else(|| {
                OnrampError::Config(
                    "onramp_webhook_secret_ref must be a secret:// reference".to_string(),
                )
            })?;
        let referrer_domain = cfg
            .onramp_referrer_domain
            .clone()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| OnrampError::Config("onramp_referrer_domain is not set".to_string()))?;
        let api_base_url = cfg
            .onramp_api_base_url
            .clone()
            .unwrap_or_else(|| STAGING_API_BASE.to_string());
        Self::new(
            api_base_url,
            api_key_ref,
            webhook_secret_ref,
            referrer_domain,
            resolver,
        )
    }

    pub fn new(
        api_base_url: String,
        api_key_ref: String,
        webhook_secret_ref: String,
        referrer_domain: String,
        resolver: Arc<dyn SecretResolver>,
    ) -> Result<Self, OnrampError> {
        if !api_key_ref.starts_with("secret://") || !webhook_secret_ref.starts_with("secret://") {
            return Err(OnrampError::Config(
                "onramp credentials must be secret:// references".to_string(),
            ));
        }
        let base = api_base_url.trim_end_matches('/').to_string();
        let loopback = base.starts_with("http://127.0.0.1") || base.starts_with("http://localhost");
        let environment = if loopback {
            OnrampEnvironment::TestFixtures
        } else {
            if !base.starts_with("https://") {
                return Err(OnrampError::Config(
                    "onramp api base must be https (loopback http is for fixtures)".to_string(),
                ));
            }
            // Sandbox means the host must SAY so. The production
            // host (api.transak.com) and any other host are
            // refused: this build cannot be pointed at production
            // by configuration.
            let staging_named =
                base.contains("stg") || base.contains("staging") || base.contains("sandbox");
            if !staging_named {
                return Err(OnrampError::Config(
                    "onramp api base is not a staging host; this build has no production mode"
                        .to_string(),
                ));
            }
            OnrampEnvironment::Sandbox
        };
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|err| OnrampError::Config(format!("http client: {err}")))?;
        Ok(Self {
            http,
            api_base_url: base,
            api_key_ref,
            webhook_secret_ref,
            referrer_domain,
            resolver,
            environment,
        })
    }

    fn api_key(&self) -> Result<String, OnrampError> {
        self.resolver
            .resolve(&self.api_key_ref)
            .ok_or(OnrampError::SecretUnavailable)
    }

    fn webhook_secret(&self) -> Result<String, OnrampError> {
        self.resolver
            .resolve(&self.webhook_secret_ref)
            .ok_or(OnrampError::SecretUnavailable)
    }

    /// Mint a fresh access token from the API key. Called per
    /// operation; the token is used for that call and dropped.
    async fn access_token(&self) -> Result<String, OnrampError> {
        let url = format!("{}/partners/api/v2/refresh-token", self.api_base_url);
        let response = self
            .http
            .post(url)
            .json(&json!({ "apiKey": self.api_key()? }))
            .send()
            .await
            .map_err(|err| OnrampError::Transport(format!("refresh-token send: {err}")))?;
        if !response.status().is_success() {
            return Err(OnrampError::Transport(format!(
                "refresh-token answered {}",
                response.status()
            )));
        }
        let body: Value = response
            .json()
            .await
            .map_err(|err| OnrampError::Transport(format!("refresh-token body: {err}")))?;
        body.pointer("/data/accessToken")
            .or_else(|| body.get("accessToken"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| OnrampError::Transport("refresh-token carried no accessToken".into()))
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Transak's status vocabulary → the normalised status. Unknown
/// words map to `Unknown`, never to a guessed success.
fn map_status(raw: &str) -> ProviderOrderStatus {
    match raw {
        "COMPLETED" => ProviderOrderStatus::Settled,
        "FAILED" | "CANCELLED" => ProviderOrderStatus::Failed,
        "REFUNDED" => ProviderOrderStatus::Refunded,
        "EXPIRED" => ProviderOrderStatus::Expired,
        "AWAITING_PAYMENT_FROM_USER"
        | "PAYMENT_DONE_MARKED_BY_USER"
        | "PROCESSING"
        | "PENDING_DELIVERY_FROM_TRANSAK"
        | "ORDER_CREATED" => ProviderOrderStatus::Pending,
        _ => ProviderOrderStatus::Unknown,
    }
}

/// Amounts arrive as JSON numbers or strings depending on the
/// endpoint; both go through their string form into `Decimal`,
/// never through a float.
fn parse_amount(value: Option<&Value>) -> Option<Decimal> {
    match value? {
        Value::String(text) => text.trim().parse::<Decimal>().ok(),
        Value::Number(number) => number.to_string().parse::<Decimal>().ok(),
        _ => None,
    }
}

fn order_from_json(value: &Value) -> Result<ProviderOrder, OnrampError> {
    let provider_order_id = value
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let partner_order_id = value
        .get("partnerOrderId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let status_raw = value
        .get("status")
        .and_then(Value::as_str)
        .ok_or_else(|| OnrampError::BadPayload("order carried no status".to_string()))?;
    Ok(ProviderOrder {
        provider_order_id,
        partner_order_id,
        status: map_status(status_raw),
        delivered_amount: parse_amount(value.get("cryptoAmount")),
        tx_hash: value
            .get("transactionHash")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// Decode one base64url JWT segment to JSON.
fn decode_jwt_segment(segment: &str) -> Result<Value, OnrampError> {
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(segment.trim_end_matches('='))
        .map_err(|_| OnrampError::BadPayload("webhook JWT segment is not base64url".into()))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| OnrampError::BadPayload("webhook JWT segment is not JSON".into()))
}

impl TransakClient {
    async fn create_session_inner(
        &self,
        request: &CreateSessionRequest,
    ) -> Result<CreatedSession, OnrampError> {
        if request.wallet_address.trim().is_empty() {
            return Err(OnrampError::InvalidRequest(
                "wallet address is required".to_string(),
            ));
        }
        let token = self.access_token().await?;
        let url = format!("{}/api/v2/auth/session", self.api_base_url);
        let widget_params = json!({
            "apiKey": self.api_key()?,
            "referrerDomain": self.referrer_domain,
            // The destination is the merchant's contract wallet,
            // set by us and locked against payer edits.
            "walletAddress": request.wallet_address,
            "disableWalletAddressForm": true,
            "cryptoCurrencyCode": request.asset,
            "network": request.network,
            "fiatAmount": request.fiat_amount.to_string(),
            "fiatCurrency": request.fiat_currency,
            "partnerOrderId": request.partner_order_id,
            "productsAvailed": "BUY",
            "defaultPaymentMethod": "credit_debit_card",
        });
        let response = self
            .http
            .post(url)
            // Transak names the header `access-token`; the bearer
            // form is sent as well so either documented reading of
            // the session API accepts the call.
            .header("access-token", &token)
            .bearer_auth(&token)
            .json(&json!({ "widgetParams": widget_params }))
            .send()
            .await
            .map_err(|err| OnrampError::Transport(format!("session send: {err}")))?;
        if !response.status().is_success() {
            return Err(OnrampError::Transport(format!(
                "session answered {}",
                response.status()
            )));
        }
        let body: Value = response
            .json()
            .await
            .map_err(|err| OnrampError::Transport(format!("session body: {err}")))?;
        let widget_url = body
            .pointer("/data/widgetUrl")
            .or_else(|| body.pointer("/data/url"))
            .or_else(|| body.get("widgetUrl"))
            .and_then(Value::as_str)
            .ok_or_else(|| OnrampError::Transport("session carried no widgetUrl".into()))?
            .to_string();
        Ok(CreatedSession {
            widget_url,
            expires_at_unix: now_unix() + WIDGET_TTL_SECS,
        })
    }

    async fn session_status_inner(
        &self,
        partner_order_id: &str,
    ) -> Result<ProviderOrder, OnrampError> {
        let token = self.access_token().await?;
        let url = format!("{}/api/v2/orders", self.api_base_url);
        let response = self
            .http
            .get(url)
            .header("access-token", &token)
            .bearer_auth(&token)
            .query(&[("partnerOrderId", partner_order_id)])
            .send()
            .await
            .map_err(|err| OnrampError::Transport(format!("orders send: {err}")))?;
        if !response.status().is_success() {
            return Err(OnrampError::Transport(format!(
                "orders answered {}",
                response.status()
            )));
        }
        let body: Value = response
            .json()
            .await
            .map_err(|err| OnrampError::Transport(format!("orders body: {err}")))?;
        let orders = body
            .pointer("/data/response")
            .or_else(|| body.get("data"))
            .or_else(|| body.get("response"))
            .cloned()
            .unwrap_or(Value::Null);
        let first = match &orders {
            Value::Array(items) => items.first().cloned(),
            Value::Object(_) => Some(orders.clone()),
            _ => None,
        };
        match first {
            // No order yet under our id: the payer has not
            // started. That is `Pending`, not an error.
            None => Ok(ProviderOrder {
                provider_order_id: String::new(),
                partner_order_id: partner_order_id.to_string(),
                status: ProviderOrderStatus::Pending,
                delivered_amount: None,
                tx_hash: None,
            }),
            Some(order) => order_from_json(&order),
        }
    }

    fn verify_provider_webhook(&self, raw_body: &[u8], signature: Option<&str>) -> bool {
        let Ok(secret) = self.webhook_secret() else {
            return false;
        };
        // Scheme 1: HMAC-SHA256 hex over the raw body, delivered
        // in the `x-transak-signature` header.
        if let Some(signature) = signature {
            let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
                return false;
            };
            mac.update(raw_body);
            let Ok(expected) = hex::decode(signature.trim().to_lowercase()) else {
                return false;
            };
            return mac.verify_slice(&expected).is_ok();
        }
        // Scheme 2 (Transak's current documented scheme): the
        // body's `data` field is an HS256 JWT signed with the
        // partner secret.
        let Ok(body) = serde_json::from_slice::<Value>(raw_body) else {
            return false;
        };
        let Some(jwt) = body.get("data").and_then(Value::as_str) else {
            return false;
        };
        let parts: Vec<&str> = jwt.split('.').collect();
        if parts.len() != 3 {
            return false;
        }
        let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
            return false;
        };
        mac.update(format!("{}.{}", parts[0], parts[1]).as_bytes());
        let Ok(provided) =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[2].trim_end_matches('='))
        else {
            return false;
        };
        mac.verify_slice(&provided).is_ok()
    }

    fn parse_webhook(&self, raw_body: &[u8]) -> Result<ProviderOrder, OnrampError> {
        let body: Value = serde_json::from_slice(raw_body)
            .map_err(|err| OnrampError::BadPayload(format!("webhook body: {err}")))?;
        // JWT-signed deliveries carry the event inside the token.
        if let Some(jwt) = body.get("data").and_then(Value::as_str) {
            let parts: Vec<&str> = jwt.split('.').collect();
            if parts.len() == 3 {
                let payload = decode_jwt_segment(parts[1])?;
                let data = payload.get("webhookData").cloned().unwrap_or(payload);
                return order_from_json(&data);
            }
        }
        let data = body
            .get("webhookData")
            .cloned()
            .unwrap_or_else(|| body.clone());
        order_from_json(&data)
    }
}

impl OnrampProvider for TransakClient {
    fn provider_id(&self) -> &'static str {
        PROVIDER_ID
    }

    fn environment(&self) -> OnrampEnvironment {
        self.environment
    }

    fn create_session<'a>(
        &'a self,
        request: &'a CreateSessionRequest,
    ) -> OnrampFuture<'a, CreatedSession> {
        Box::pin(self.create_session_inner(request))
    }

    fn session_status<'a>(&'a self, partner_order_id: &'a str) -> OnrampFuture<'a, ProviderOrder> {
        Box::pin(self.session_status_inner(partner_order_id))
    }

    fn verify_provider_webhook(&self, raw_body: &[u8], signature: Option<&str>) -> bool {
        TransakClient::verify_provider_webhook(self, raw_body, signature)
    }

    fn parse_webhook(&self, raw_body: &[u8]) -> Result<ProviderOrder, OnrampError> {
        TransakClient::parse_webhook(self, raw_body)
    }
}

#[cfg(test)]
mod tests;
