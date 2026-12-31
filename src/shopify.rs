//! Shopify integration boundary, feature `shopify`, off by default.
//!
//! Sandbox / dev-store only. This module is the pure verification and
//! mapping layer: it performs no network calls, reads no environment
//! and stores nothing, so every function is testable in isolation and
//! the caller (a future route adapter) stays responsible for effects.
//!
//! Honesty rules enforced here:
//! - Webhook authenticity is HMAC-SHA256 over the exact raw body,
//!   verified with the `hmac`/`sha2` libraries (`Mac::verify_slice`,
//!   constant-time). A malformed, missing or wrong signature is
//!   rejected, never accepted: verification fails closed.
//! - An empty shared secret rejects everything. There is no default
//!   or placeholder secret anywhere in this module.
//! - Nothing here claims an order was processed. The order mapping
//!   only converts a verified webhook payload into an invoice draft
//!   value; creating the invoice is the caller's job, after
//!   verification has returned `true`.
//! - The OAuth token exchange is represented only as a request
//!   builder. No function in this module returns a fabricated access
//!   token.

use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Verify a Shopify webhook `X-Shopify-Hmac-Sha256` header.
///
/// Shopify sends the base64-encoded HMAC-SHA256 of the raw request
/// body, keyed with the app's shared secret. Returns `true` only for
/// an exact, well-formed match; every other input (empty secret,
/// invalid base64, wrong length, wrong digest) returns `false`.
#[must_use]
pub fn verify_shopify_webhook(secret: &str, body: &[u8], signature_base64: &str) -> bool {
    if secret.is_empty() || signature_base64.is_empty() {
        return false;
    }
    let Ok(signature) = base64::engine::general_purpose::STANDARD.decode(signature_base64.trim())
    else {
        return false;
    };
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&signature).is_ok()
}

/// Escape one OAuth message component the way Shopify specifies for
/// callback HMAC validation: `&` and `%` are percent-escaped first,
/// then `=` is written as `%3D` inside values.
fn escape_oauth_component(raw: &str, is_value: bool) -> String {
    let escaped = raw.replace('%', "%25").replace('&', "%26");
    if is_value {
        escaped.replace('=', "%3D")
    } else {
        escaped
    }
}

/// Verify the `hmac` query parameter of a Shopify OAuth callback.
///
/// The message is every other parameter as `key=value`, keys sorted,
/// pairs joined with `&`, with Shopify's escaping applied. The
/// provided digest is hex-encoded HMAC-SHA256 and is compared by the
/// `hmac` library in constant time. Fails closed on any malformed
/// input.
#[must_use]
pub fn verify_shopify_oauth_hmac(
    secret: &str,
    params: &[(String, String)],
    provided_hmac_hex: &str,
) -> bool {
    if secret.is_empty() || provided_hmac_hex.is_empty() {
        return false;
    }
    let mut pairs: Vec<(&str, &str)> = params
        .iter()
        .filter(|(key, _)| key != "hmac" && key != "signature")
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let message = pairs
        .iter()
        .map(|(key, value)| {
            format!(
                "{}={}",
                escape_oauth_component(key, false),
                escape_oauth_component(value, true)
            )
        })
        .collect::<Vec<_>>()
        .join("&");
    let Ok(provided) = hex::decode(provided_hmac_hex.trim()) else {
        return false;
    };
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(message.as_bytes());
    mac.verify_slice(&provided).is_ok()
}

/// Build the OAuth authorization URL for installing the app on a dev
/// store. Pure string construction; visiting the URL is the caller's
/// job.
#[must_use]
pub fn build_shopify_auth_url(
    client_id: &str,
    redirect_uri: &str,
    scopes: &[&str],
    shop_domain: &str,
    state: &str,
) -> String {
    format!(
        "https://{shop_domain}/admin/oauth/authorize?client_id={client_id}&scope={}&redirect_uri={redirect_uri}&state={state}",
        scopes.join(",")
    )
}

/// The form fields of the OAuth code-for-token exchange request.
///
/// This only describes the request an adapter would POST to
/// `https://{shop}/admin/oauth/access_token`. It returns no token:
/// a token exists only after Shopify's real response, which this
/// module never fabricates.
#[must_use]
pub fn build_token_exchange_form(
    client_id: &str,
    client_secret: &str,
    code: &str,
) -> Vec<(String, String)> {
    vec![
        ("client_id".to_string(), client_id.to_string()),
        ("client_secret".to_string(), client_secret.to_string()),
        ("code".to_string(), code.to_string()),
        ("grant_type".to_string(), "authorization_code".to_string()),
    ]
}

/// A Shopify `orders/create` webhook payload, reduced to the fields
/// the invoice draft needs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ShopifyOrderWebhook {
    /// Shopify order id.
    pub id: u64,
    /// Order total as a decimal string, exactly as Shopify sends it.
    pub total_price: String,
    /// ISO 4217 currency code, for example `USD`.
    pub currency: String,
    /// Financial status, for example `paid` or `pending`.
    pub financial_status: String,
}

/// An invoice draft derived from a verified order webhook. A draft
/// is not a paid invoice and not proof of settlement; it is the
/// input a caller would hand to the invoice module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceDraft {
    /// Stable external reference: the Shopify order id.
    pub external_order_id: u64,
    /// Total in the currency's minor units (cents), parsed without
    /// floating point.
    pub amount_minor: i64,
    /// ISO 4217 currency code, upper-case.
    pub currency: String,
    /// Whether Shopify reported the order as paid. An unpaid order
    /// still maps to a draft, with this flag `false`, so the caller
    /// cannot mistake it for settlement.
    pub shopify_reported_paid: bool,
}

/// Why an order webhook could not be mapped to an invoice draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShopifyMappingError {
    /// `total_price` was not a non-negative decimal string.
    InvalidAmount(String),
    /// Currency was not a three-letter code.
    InvalidCurrency(String),
    /// Order id was zero, which Shopify never assigns.
    InvalidOrderId,
}

impl std::fmt::Display for ShopifyMappingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidAmount(raw) => write!(f, "invalid Shopify total_price: {raw}"),
            Self::InvalidCurrency(raw) => write!(f, "invalid Shopify currency: {raw}"),
            Self::InvalidOrderId => write!(f, "invalid Shopify order id: 0"),
        }
    }
}

impl std::error::Error for ShopifyMappingError {}

/// Parse a decimal string into minor units with checked integer
/// arithmetic only. Rejects signs, exponents, more than two decimal
/// places and anything non-numeric.
fn parse_amount_minor(raw: &str) -> Result<i64, ShopifyMappingError> {
    let invalid = || ShopifyMappingError::InvalidAmount(raw.to_string());
    let (whole, fraction) = match raw.trim().split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (raw.trim(), ""),
    };
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 2
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(invalid());
    }
    let whole_minor = whole
        .parse::<i64>()
        .map_err(|_| invalid())?
        .checked_mul(100)
        .ok_or_else(&invalid)?;
    let fraction_minor = format!("{fraction:0<2}")
        .parse::<i64>()
        .map_err(|_| invalid())?;
    whole_minor.checked_add(fraction_minor).ok_or_else(invalid)
}

/// Map a verified order webhook to an invoice draft.
///
/// Call this only after [`verify_shopify_webhook`] returned `true`
/// for the same raw body; the mapping itself performs no
/// verification and marks nothing paid.
///
/// # Errors
/// Returns [`ShopifyMappingError`] for a zero order id, a malformed
/// amount or a malformed currency.
pub fn order_to_invoice_draft(
    order: &ShopifyOrderWebhook,
) -> Result<InvoiceDraft, ShopifyMappingError> {
    if order.id == 0 {
        return Err(ShopifyMappingError::InvalidOrderId);
    }
    let currency = order.currency.trim().to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(ShopifyMappingError::InvalidCurrency(order.currency.clone()));
    }
    Ok(InvoiceDraft {
        external_order_id: order.id,
        amount_minor: parse_amount_minor(&order.total_price)?,
        currency,
        shopify_reported_paid: order.financial_status == "paid",
    })
}

/// Validate a shop domain from user or callback input.
///
/// Only the canonical `<shop>.myshopify.com` form is accepted: one
/// DNS label of lowercase letters, digits and interior hyphens.
/// Anything else (a bare host, a custom domain, a URL, a path, an
/// upper-case or multi-label host) is rejected, so a validated
/// domain is always safe to interpolate into a Shopify admin URL.
#[must_use]
pub fn validate_shop_domain(raw: &str) -> Option<String> {
    let domain = raw.trim().to_ascii_lowercase();
    let label = domain.strip_suffix(".myshopify.com")?;
    if label.is_empty()
        || label.len() > 63
        || label.starts_with('-')
        || label.ends_with('-')
        || !label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return None;
    }
    Some(domain)
}

/// The token endpoint for a validated shop domain. Every grant
/// (authorization code, token exchange, refresh) posts here.
#[must_use]
pub fn token_endpoint_url(shop_domain: &str) -> String {
    format!("https://{shop_domain}/admin/oauth/access_token")
}

/// A parsed token-endpoint response. The token values are
/// credentials: callers store them through the secret provider and
/// never log or return them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenResponse {
    /// The Admin API access token.
    pub access_token: String,
    /// The granted access scopes, exactly as Shopify reports them.
    pub scope: String,
    /// Seconds until the access token expires, when Shopify
    /// reports one (expiring tokens always do).
    pub expires_in: Option<i64>,
    /// The refresh token for an expiring offline token, when issued.
    pub refresh_token: Option<String>,
}

#[derive(serde::Deserialize)]
struct TokenResponseWire {
    access_token: String,
    scope: String,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
}

/// Parse a token-endpoint response body. A body without a
/// non-empty access token is an error, never an empty success:
/// Shopify error payloads (`{"error": ...}`) fail here.
pub fn parse_token_response(body: &[u8]) -> Result<TokenResponse, String> {
    let wire: TokenResponseWire =
        serde_json::from_slice(body).map_err(|e| format!("invalid token response: {e}"))?;
    if wire.access_token.trim().is_empty() {
        return Err("token response carried no access token".to_string());
    }
    Ok(TokenResponse {
        access_token: wire.access_token,
        scope: wire.scope,
        expires_in: wire.expires_in,
        refresh_token: wire.refresh_token.filter(|token| !token.trim().is_empty()),
    })
}

/// Verified claims of a Shopify ID token (the JWT App Bridge
/// sends for an embedded app session).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdTokenClaims {
    /// The shop the session belongs to, from the `dest` claim.
    pub shop_domain: String,
    /// The Shopify user id (`sub` claim).
    pub subject: String,
}

/// Why an ID token was refused. Every variant fails closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdTokenError {
    /// Not three base64url segments, bad encoding, or bad JSON.
    Malformed,
    /// The `alg` header was not HS256.
    UnexpectedAlgorithm,
    /// The HMAC-SHA256 signature did not verify.
    BadSignature,
    /// A required claim was missing or had the wrong shape.
    BadClaims,
    /// `aud` did not name this app's client id.
    WrongAudience,
    /// `dest`/`iss` did not name a valid shop for this token.
    WrongDestination,
    /// `exp` is in the past, or `nbf` is in the future.
    NotYetValidOrExpired,
}

impl std::fmt::Display for IdTokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::Malformed => "malformed ID token",
            Self::UnexpectedAlgorithm => "unexpected ID token algorithm",
            Self::BadSignature => "ID token signature check failed",
            Self::BadClaims => "ID token claims are invalid",
            Self::WrongAudience => "ID token audience does not match this app",
            Self::WrongDestination => "ID token destination does not match a shop",
            Self::NotYetValidOrExpired => "ID token is expired or not yet valid",
        };
        f.write_str(text)
    }
}

impl std::error::Error for IdTokenError {}

#[derive(serde::Deserialize)]
struct IdTokenPayload {
    iss: String,
    dest: String,
    sub: String,
    exp: i64,
    nbf: Option<i64>,
}

/// Verify a Shopify ID token and extract its claims.
///
/// Follows Shopify's documented validation (shopify.dev,
/// "Authenticate an embedded app without a template", checked
/// 2026-12-29): strict compact JWS shape, HS256 signature keyed
/// with the app client secret (verified by `jsonwebtoken` with
/// `Algorithm::HS256` pinned), `aud` equal to the client id, `dest`
/// naming the shop and `iss` equal to `dest` + `/admin`, `exp` in
/// the future and `nbf` in the past. `now_unix` is supplied by the
/// caller so tests control the clock.
pub fn verify_shopify_id_token(
    client_secret: &str,
    token: &str,
    client_id: &str,
    now_unix: i64,
) -> Result<IdTokenClaims, IdTokenError> {
    if client_secret.is_empty() || client_id.is_empty() {
        return Err(IdTokenError::BadClaims);
    }
    let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
    validation.leeway = 0;
    validation.validate_exp = false;
    validation.validate_nbf = false;
    validation.set_audience(&[client_id]);
    validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    let key = jsonwebtoken::DecodingKey::from_secret(client_secret.as_bytes())
        .map_err(|_| IdTokenError::BadClaims)?;
    let token_data = jsonwebtoken::decode::<IdTokenPayload>(token, &key, &validation).map_err(
        |err| match err.kind() {
            jsonwebtoken::errors::ErrorKind::InvalidAlgorithm
            | jsonwebtoken::errors::ErrorKind::InvalidAlgorithmName => {
                IdTokenError::UnexpectedAlgorithm
            }
            jsonwebtoken::errors::ErrorKind::InvalidSignature => IdTokenError::BadSignature,
            jsonwebtoken::errors::ErrorKind::InvalidAudience => IdTokenError::WrongAudience,
            jsonwebtoken::errors::ErrorKind::ExpiredSignature
            | jsonwebtoken::errors::ErrorKind::ImmatureSignature => {
                IdTokenError::NotYetValidOrExpired
            }
            jsonwebtoken::errors::ErrorKind::MissingRequiredClaim(_) => IdTokenError::BadClaims,
            _ => IdTokenError::Malformed,
        },
    )?;
    let payload = token_data.claims;
    let shop_domain = payload
        .dest
        .strip_prefix("https://")
        .and_then(validate_shop_domain)
        .ok_or(IdTokenError::WrongDestination)?;
    if payload.iss != format!("{}/admin", payload.dest) {
        return Err(IdTokenError::WrongDestination);
    }
    if payload.exp <= now_unix || payload.nbf.is_some_and(|nbf| nbf > now_unix) {
        return Err(IdTokenError::NotYetValidOrExpired);
    }
    if payload.sub.trim().is_empty() {
        return Err(IdTokenError::BadClaims);
    }
    Ok(IdTokenClaims {
        shop_domain,
        subject: payload.sub,
    })
}

/// The form fields of the token-exchange grant: the embedded
/// app's ID token traded for an expiring offline access token.
///
/// This is Shopify's recommended flow for embedded apps
/// (shopify.dev, checked 2026-12-29). Like the builders above it
/// returns no token: a token exists only after Shopify's real
/// response, parsed by [`parse_token_response`].
#[must_use]
pub fn build_token_exchange_grant_form(
    client_id: &str,
    client_secret: &str,
    id_token: &str,
) -> Vec<(String, String)> {
    vec![
        ("client_id".to_string(), client_id.to_string()),
        ("client_secret".to_string(), client_secret.to_string()),
        (
            "grant_type".to_string(),
            "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
        ),
        ("subject_token".to_string(), id_token.to_string()),
        (
            "subject_token_type".to_string(),
            "urn:ietf:params:oauth:token-type:id_token".to_string(),
        ),
        (
            "requested_token_type".to_string(),
            "urn:shopify:params:oauth:token-type:offline-access-token".to_string(),
        ),
        ("expiring".to_string(), "1".to_string()),
    ]
}

/// The form fields of the refresh grant for an expiring offline
/// token. Shopify retires the previous refresh token on every
/// refresh, so the caller must store the new pair together.
#[must_use]
pub fn build_refresh_token_form(
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Vec<(String, String)> {
    vec![
        ("client_id".to_string(), client_id.to_string()),
        ("client_secret".to_string(), client_secret.to_string()),
        ("grant_type".to_string(), "refresh_token".to_string()),
        ("refresh_token".to_string(), refresh_token.to_string()),
    ]
}

#[cfg(test)]
mod tests;
