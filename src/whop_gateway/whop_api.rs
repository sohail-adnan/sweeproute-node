//! Whop wire client for the fiat-gateway adapter (feature
//! `fiat-whop`). One client serves ONE merchant connection:
//! it holds that connection's API-key `secret://` reference
//! and resolves it per call through the injected resolver.
//!
//! Integration shape (Whop's published API documentation,
//! read 2026-12-30):
//! - Base: sandbox `https://sandbox-api.whop.com/api/v1`;
//!   production `https://api.whop.com/api/v1` is refused at
//!   construction — there is no code path in this build that
//!   can call Whop production.
//! - Auth: `Authorization: Bearer <Account API key>`.
//! - Connect proof: `GET /webhooks?account_id=<biz_…>` — the
//!   documented list call that requires the account id, so a
//!   success proves the key belongs to the account.
//! - Checkout: `POST /checkout_configurations` with a
//!   top-level `account_id`, an inline one-time `variant`
//!   (`billing_type: "one_time"`, `initial_price`,
//!   `currency`), `mode: "payment"`, `redirect_url`, and
//!   `metadata` — metadata is copied by Whop to the payment
//!   and every webhook, which is how our session id
//!   round-trips. The response carries `id` (`ch_…`) and
//!   `purchase_url`.
//! - Refund: `POST /payments/{id}/refund` with an optional
//!   `partial_amount` and the `Idempotency-Key` header; the
//!   response is the updated payment with a cumulative
//!   `refunded_amount`.
//!
//! Amounts: `initial_price` is an exact JSON number built
//! from the `Decimal`'s string form — never a float.
//! `partial_amount` and `refunded_amount` cross the wire in
//! minor units; both are parsed defensively (a bare number or
//! an `{amount}` object), and anything else is reported as
//! absent rather than guessed.
//!
//! Library-first: `reqwest` + `serde_json` for HTTP/JSON (the
//! exchange adapter's stack). Hand-rolled remainder: Whop's
//! field vocabulary — no library carries it.

use std::sync::Arc;

use serde_json::{json, Number, Value};

use crate::exchange_conversion::SecretResolver;

use super::{
    CreateCheckoutRequest, CreatedCheckout, RefundOutcome, WhopEnvironment, WhopError, WhopFuture,
    WhopProvider, PRODUCTION_API_BASE,
};

pub const PROVIDER_ID: &str = "whop";

pub struct WhopApiClient {
    http: reqwest::Client,
    api_base_url: String,
    api_key_ref: String,
    resolver: Arc<dyn SecretResolver>,
    environment: WhopEnvironment,
}

impl WhopApiClient {
    /// Build a client for one connection. The API key must
    /// arrive as a `secret://` reference and the base must not
    /// be the production host; both are refused here, before
    /// any network call exists.
    pub fn new(
        api_base_url: String,
        api_key_ref: String,
        resolver: Arc<dyn SecretResolver>,
        environment: WhopEnvironment,
    ) -> Result<Self, WhopError> {
        if !api_key_ref.starts_with("secret://") {
            return Err(WhopError::Config(
                "whop api key must be a secret:// reference".to_string(),
            ));
        }
        let base = api_base_url.trim().trim_end_matches('/').to_string();
        if base == PRODUCTION_API_BASE || base.starts_with("https://api.whop.com") {
            return Err(WhopError::Config(
                "the production Whop host is refused in this build (sandbox only)".to_string(),
            ));
        }
        let http = reqwest::Client::builder()
            .build()
            .map_err(|error| WhopError::Config(format!("http client: {error}")))?;
        Ok(Self {
            http,
            api_base_url: base,
            api_key_ref,
            resolver,
            environment,
        })
    }

    fn api_key(&self) -> Result<String, WhopError> {
        self.resolver
            .resolve(&self.api_key_ref)
            .ok_or(WhopError::SecretUnavailable)
    }

    async fn send_json(&self, request: reqwest::RequestBuilder) -> Result<Value, WhopError> {
        let response = request
            .send()
            .await
            .map_err(|error| WhopError::Transport(format!("whop request failed: {error}")))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| WhopError::Transport(format!("whop response read: {error}")))?;
        if !status.is_success() {
            // The status is safe to report; the body is not
            // (it can echo request material), so it is dropped.
            return Err(WhopError::Transport(format!("whop answered HTTP {status}")));
        }
        serde_json::from_str(&body)
            .map_err(|error| WhopError::BadPayload(format!("whop response did not parse: {error}")))
    }
}

/// Read a minor-unit amount out of a Whop payload field,
/// tolerating the two shapes Whop uses (a bare number, or an
/// object carrying `amount`). Anything else — floats with a
/// fractional part, strings, missing — is `None`: reported as
/// absent, never guessed.
fn minor_amount(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(number)) => number.as_i64(),
        Some(Value::Object(map)) => map
            .get("amount")
            .and_then(|amount| minor_amount(Some(amount))),
        _ => None,
    }
}

impl WhopProvider for WhopApiClient {
    fn provider_id(&self) -> &'static str {
        PROVIDER_ID
    }

    fn environment(&self) -> WhopEnvironment {
        self.environment
    }

    fn verify_account<'a>(&'a self, account_id: &'a str) -> WhopFuture<'a, ()> {
        Box::pin(async move {
            let key = self.api_key()?;
            let url = format!("{}/webhooks", self.api_base_url);
            self.send_json(
                self.http
                    .get(url)
                    .bearer_auth(key)
                    .query(&[("account_id", account_id)]),
            )
            .await?;
            Ok(())
        })
    }

    fn create_checkout<'a>(
        &'a self,
        request: &'a CreateCheckoutRequest,
    ) -> WhopFuture<'a, CreatedCheckout> {
        Box::pin(async move {
            let key = self.api_key()?;
            // The exact decimal text, parsed as a JSON number:
            // never routed through a float in our code.
            let price: Number =
                serde_json::from_str(&request.amount.to_string()).map_err(|_| {
                    WhopError::InvalidRequest("amount is not a JSON number".to_string())
                })?;
            let mut body = json!({
                "account_id": request.account_id,
                "mode": "payment",
                "variant": {
                    "billing_type": "one_time",
                    "initial_price": price,
                    "currency": request.currency,
                },
                "metadata": {
                    "sweeproute_session_id": request.session_id,
                    "sweeproute_checkout_id": request.checkout_id,
                    "sweeproute_invoice_id": request.invoice_id,
                },
            });
            if let Some(redirect_url) = &request.redirect_url {
                body["redirect_url"] = json!(redirect_url);
            }
            let url = format!("{}/checkout_configurations", self.api_base_url);
            let response = self
                .send_json(self.http.post(url).bearer_auth(key).json(&body))
                .await?;
            let configuration_id = response
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    WhopError::BadPayload("checkout configuration has no id".to_string())
                })?
                .to_string();
            let purchase_url = response
                .get("purchase_url")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    WhopError::BadPayload("checkout configuration has no purchase_url".to_string())
                })?
                .to_string();
            Ok(CreatedCheckout {
                configuration_id,
                purchase_url,
            })
        })
    }

    fn refund_payment<'a>(
        &'a self,
        payment_id: &'a str,
        partial_amount_minor: Option<i64>,
        idempotency_key: &'a str,
    ) -> WhopFuture<'a, RefundOutcome> {
        Box::pin(async move {
            if !payment_id.starts_with("pay_") {
                return Err(WhopError::InvalidRequest(
                    "whop payment id must start with pay_".to_string(),
                ));
            }
            let key = self.api_key()?;
            let mut body = json!({});
            if let Some(amount) = partial_amount_minor {
                if amount <= 0 {
                    return Err(WhopError::InvalidRequest(
                        "partial refund amount must be positive".to_string(),
                    ));
                }
                body["partial_amount"] = json!(amount);
            }
            let url = format!("{}/payments/{payment_id}/refund", self.api_base_url);
            let response = self
                .send_json(
                    self.http
                        .post(url)
                        .bearer_auth(key)
                        .header("Idempotency-Key", idempotency_key)
                        .json(&body),
                )
                .await?;
            Ok(RefundOutcome {
                payment_id: payment_id.to_string(),
                refunded_amount_minor: minor_amount(response.get("refunded_amount")),
            })
        })
    }
}

#[cfg(test)]
mod tests;
