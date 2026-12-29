//! Shopify app HTTP handlers (feature `shopify`, off by default).
//!
//! Wiring for the merged verification and mapping boundary in
//! `crate::shopify` (PR 223). Rules kept from the boundary:
//! - The access and refresh token values exist only inside the
//!   secret provider. Handlers store them with
//!   [`crate::secrets::SecretProvider::put`] and persist only the
//!   returned reference and fingerprint (migration 0018). No
//!   handler returns, logs or stores a token value.
//! - The OAuth callback trusts nothing from the query string
//!   until the HMAC check in the boundary has passed, and the
//!   install state nonce is single-use and short lived, so a
//!   replayed callback is refused.
//! - Install and link actions are Casbin-gated
//!   (`crate::rbac`, resource `shopify`) in the tenant domain.
//!   The callback itself is bound by the state nonce instead:
//!   Shopify redirects the merchant's browser, and the nonce is
//!   what ties that redirect to the tenant that started it.
//!
//! Token grants follow Shopify's current developer documentation
//! (shopify.dev, "About app authentication" and "Authenticate an
//! embedded app without a template", checked 2026-12-29): every
//! grant posts to `https://{shop}/admin/oauth/access_token`, and
//! new apps must request expiring tokens (`expiring=1`), so the
//! code exchange below always asks for one and stores the refresh
//! token beside the access token.

use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::Redirect,
    Json,
};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{json, Value};

use super::session::{delete_secret_ref, err, require_auth};
use super::NodeState;
use crate::rbac::{authorize_tenant, Action, Resource};
use crate::secrets::SecretRef;
use crate::shopify::{
    build_refresh_token_form, build_shopify_auth_url, build_token_exchange_form,
    build_token_exchange_grant_form, parse_token_response, token_endpoint_url,
    validate_shop_domain, verify_shopify_id_token, verify_shopify_oauth_hmac, TokenResponse,
};

pub(super) fn mount_shopify_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route("/api/shopify/install", axum::routing::get(install_redirect))
        .route(
            "/api/shopify/oauth/callback",
            axum::routing::get(oauth_callback),
        )
        .route(
            "/api/shopify/token-exchange",
            axum::routing::post(token_exchange),
        )
        .route(
            "/api/shopify/token-refresh",
            axum::routing::post(token_refresh),
        )
        .route("/api/shopify/link", axum::routing::post(link_shop))
        .route(
            "/api/shopify/webhook",
            axum::routing::post(super::shopify_webhook::receive_webhook),
        )
        .route("/api/shopify/status", axum::routing::get(status_json))
        .route("/shopify/status", axum::routing::get(status_page))
}

/// The operator's Shopify app configuration, built once at
/// startup from the central config (`crate::config`). Holds the
/// client secret REFERENCE only; the value is resolved per call
/// through the secret provider, so rotation needs no restart.
#[derive(Debug, Clone)]
pub struct ShopifyAppConfig {
    pub client_id: String,
    pub client_secret_ref: String,
    pub redirect_uri: String,
    pub scopes: Vec<String>,
    pub api_base_url: Option<String>,
}

/// The operator's Shopify app settings, with the client secret
/// resolved from the secret provider. The secret value never
/// leaves this module's grant calls.
pub(super) struct AppSettings {
    pub(super) client_id: String,
    pub(super) client_secret: String,
    redirect_uri: String,
    scopes: Vec<String>,
    api_base_url: Option<String>,
}

pub(super) fn app_settings(state: &NodeState) -> Result<AppSettings, (StatusCode, Json<Value>)> {
    let Some(app) = state.shopify.as_ref() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "shopify is not configured on this node",
        ));
    };
    let reference = SecretRef::parse(&app.client_secret_ref).map_err(|_| {
        err(
            StatusCode::SERVICE_UNAVAILABLE,
            "shopify client secret reference is invalid",
        )
    })?;
    let client_secret = state
        .secrets
        .get(&reference)
        .map_err(|_| {
            err(
                StatusCode::SERVICE_UNAVAILABLE,
                "shopify client secret is unavailable",
            )
        })?
        .expose_secret()
        .to_string();
    if client_secret.trim().is_empty() {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "shopify client secret is unavailable",
        ));
    }
    Ok(AppSettings {
        client_id: app.client_id.clone(),
        client_secret,
        redirect_uri: app.redirect_uri.clone(),
        scopes: app.scopes.clone(),
        api_base_url: app.api_base_url.clone(),
    })
}

fn token_url(settings: &AppSettings, shop_domain: &str) -> String {
    match &settings.api_base_url {
        Some(base) => format!("{}/admin/oauth/access_token", base.trim_end_matches('/')),
        None => token_endpoint_url(shop_domain),
    }
}

/// Post one grant form to the shop's token endpoint and parse the
/// answer. Shopify error answers and unreachable shops both fail
/// closed with a generic message: the response body is never
/// echoed, because a token answer must never reach a log or a
/// client by accident.
async fn post_token_form(
    settings: &AppSettings,
    shop_domain: &str,
    form: Vec<(String, String)>,
) -> Result<TokenResponse, (StatusCode, Json<Value>)> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "http client unavailable"))?;
    let response = client
        .post(token_url(settings, shop_domain))
        .form(&form)
        .send()
        .await
        .map_err(|_| err(StatusCode::BAD_GATEWAY, "shopify token grant failed"))?;
    if !response.status().is_success() {
        return Err(err(StatusCode::BAD_GATEWAY, "shopify token grant failed"));
    }
    let body = response
        .bytes()
        .await
        .map_err(|_| err(StatusCode::BAD_GATEWAY, "shopify token grant failed"))?;
    parse_token_response(&body)
        .map_err(|_| err(StatusCode::BAD_GATEWAY, "shopify token grant failed"))
}

/// Store a grant's tokens in the secret provider and persist only
/// references and fingerprints. Replaced token secrets are deleted
/// best-effort after the new references are safely stored.
async fn store_tokens(
    state: &NodeState,
    tenant_id: uuid::Uuid,
    shop_domain: &str,
    grant: &TokenResponse,
) -> Result<crate::db::ShopifyShopRecord, (StatusCode, Json<Value>)> {
    let previous = state
        .db
        .get_shopify_shop_by_domain(shop_domain)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .filter(|shop| shop.tenant_id == tenant_id);
    let (access_ref, access_fingerprint) = state
        .secrets
        .put(
            &format!("shopify-{shop_domain}-access-token"),
            &SecretString::from(grant.access_token.clone()),
        )
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let refresh = match &grant.refresh_token {
        Some(token) => Some(
            state
                .secrets
                .put(
                    &format!("shopify-{shop_domain}-refresh-token"),
                    &SecretString::from(token.clone()),
                )
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?,
        ),
        None => None,
    };
    let refresh_parts = refresh
        .as_ref()
        .map(|(reference, fingerprint)| (reference.as_str(), fingerprint.as_str()));
    let record = state
        .db
        .upsert_shopify_tokens(
            tenant_id,
            shop_domain,
            access_ref.as_str(),
            &access_fingerprint,
            refresh_parts,
            &grant.scope,
            grant.expires_in,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if let Some(previous) = previous {
        if let Some(old) = previous.access_token_ref
            && old != access_ref.as_str()
        {
            delete_secret_ref(state, &old);
        }
        if let (Some(old), Some((new_ref, _))) = (previous.refresh_token_ref, &refresh)
            && old != new_ref.as_str()
        {
            delete_secret_ref(state, &old);
        }
    }
    Ok(record)
}

#[derive(Debug, Deserialize)]
pub(super) struct InstallQuery {
    shop: String,
}

/// Start an install: bind a single-use state nonce to the caller's
/// tenant and the shop, then redirect the browser to Shopify's
/// authorize URL (the authorization code grant, for installs that
/// start outside the Shopify admin).
async fn install_redirect(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Query(query): Query<InstallQuery>,
) -> Result<Redirect, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !authorize_tenant(&state.db, &claims, Resource::Shopify, Action::Create).await {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let settings = app_settings(&state)?;
    let shop_domain = validate_shop_domain(&query.shop)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "invalid shop domain"))?;
    let nonce = crate::auth::random_hex(32);
    state
        .db
        .create_shopify_oauth_state(&nonce, claims.tenant_id, &shop_domain, 600)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let scopes: Vec<&str> = settings.scopes.iter().map(String::as_str).collect();
    Ok(Redirect::to(&build_shopify_auth_url(
        &settings.client_id,
        &settings.redirect_uri,
        &scopes,
        &shop_domain,
        &nonce,
    )))
}

/// Finish an install. Shopify redirects here with a signed query;
/// nothing is trusted until the boundary HMAC check passes and
/// the state nonce is consumed exactly once.
async fn oauth_callback(
    State(state): State<Arc<NodeState>>,
    axum::extract::RawQuery(raw_query): axum::extract::RawQuery,
) -> Result<Redirect, (StatusCode, Json<Value>)> {
    let params: Vec<(String, String)> =
        url::form_urlencoded::parse(raw_query.as_deref().unwrap_or_default().as_bytes())
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
    let lookup = |key: &str| {
        params
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    };
    let (Some(shop_raw), Some(code), Some(nonce), Some(hmac)) = (
        lookup("shop"),
        lookup("code"),
        lookup("state"),
        lookup("hmac"),
    ) else {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "shopify callback is missing required parameters",
        ));
    };
    let shop_domain = validate_shop_domain(&shop_raw)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "invalid shop domain"))?;
    let settings = app_settings(&state)?;
    if !verify_shopify_oauth_hmac(&settings.client_secret, &params, &hmac) {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "shopify callback signature check failed",
        ));
    }
    let Some((tenant_id, bound_shop)) = state
        .db
        .consume_shopify_oauth_state(&nonce)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    else {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "shopify install state is unknown or expired",
        ));
    };
    if bound_shop != shop_domain {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "shopify install state does not match the shop",
        ));
    }
    // Current Shopify guidance (shopify.dev, checked 2026-12-29):
    // new apps must use expiring access tokens, requested with
    // `expiring=1` on the code exchange; the answer then carries
    // a refresh token beside the one-hour access token.
    let mut form = build_token_exchange_form(&settings.client_id, &settings.client_secret, &code);
    form.push(("expiring".to_string(), "1".to_string()));
    let grant = post_token_form(&settings, &shop_domain, form).await?;
    store_tokens(&state, tenant_id, &shop_domain, &grant).await?;
    Ok(Redirect::to("/#shopify"))
}

/// Shared JSON shape for one shop on the status and grant
/// surfaces. Token values and references are never included.
pub(super) fn shop_json(shop: &crate::db::ShopifyShopRecord) -> Value {
    json!({
        "shop": shop.shop_domain,
        "status": shop.status,
        "scopes": shop.scopes,
        "connected": shop.access_token_ref.is_some(),
        "tokenExpiresAt": shop.token_expires_at.map(|t| t.unix_timestamp()),
        "linkedProjectId": shop.project_id,
        "chainId": shop.chain_id,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct TokenExchangeBody {
    shop: String,
    id_token: String,
}

/// The token-exchange grant: Shopify's recommended flow for
/// embedded apps (shopify.dev, checked 2026-12-29). The caller
/// presents the App Bridge ID token; the boundary verifier binds
/// it to a shop before any grant is attempted, and the shop must
/// already be registered on this node (installed through the
/// install flow or Shopify managed installation), which is what
/// binds the exchange to a tenant. No session is required: the
/// ID token itself is Shopify's proof of the merchant session,
/// and it is verified, never trusted.
async fn token_exchange(
    State(state): State<Arc<NodeState>>,
    Json(body): Json<TokenExchangeBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let shop_domain = validate_shop_domain(&body.shop)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "invalid shop domain"))?;
    let settings = app_settings(&state)?;
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let claims = verify_shopify_id_token(
        &settings.client_secret,
        &body.id_token,
        &settings.client_id,
        now_unix,
    )
    .map_err(|_| {
        err(
            StatusCode::UNAUTHORIZED,
            "shopify ID token verification failed",
        )
    })?;
    if claims.shop_domain != shop_domain {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "shopify ID token does not match the shop",
        ));
    }
    let Some(registered) = state
        .db
        .get_shopify_shop_by_domain(&shop_domain)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    else {
        return Err(err(
            StatusCode::NOT_FOUND,
            "shop is not registered on this node",
        ));
    };
    let form = build_token_exchange_grant_form(
        &settings.client_id,
        &settings.client_secret,
        &body.id_token,
    );
    let grant = post_token_form(&settings, &shop_domain, form).await?;
    let record = store_tokens(&state, registered.tenant_id, &shop_domain, &grant).await?;
    Ok(Json(shop_json(&record)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct TokenRefreshBody {
    shop: String,
}

/// Refresh an expiring offline token pair. Session + Casbin
/// gated (Rotate, tenant domain): the stored refresh token is a
/// credential, so only an operator session may spend it. Shopify
/// retires the old pair on refresh; the new pair is stored
/// together by [`store_tokens`].
async fn token_refresh(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TokenRefreshBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !authorize_tenant(&state.db, &claims, Resource::Shopify, Action::Rotate).await {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let shop_domain = validate_shop_domain(&body.shop)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "invalid shop domain"))?;
    let settings = app_settings(&state)?;
    let Some(registered) = state
        .db
        .get_shopify_shop_by_domain(&shop_domain)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .filter(|shop| shop.tenant_id == claims.tenant_id)
    else {
        return Err(err(
            StatusCode::NOT_FOUND,
            "shop is not registered on this node",
        ));
    };
    let Some(refresh_ref) = registered.refresh_token_ref.as_deref() else {
        return Err(err(
            StatusCode::CONFLICT,
            "shop has no refresh token stored",
        ));
    };
    let reference = SecretRef::parse(refresh_ref).map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "stored refresh token reference is invalid",
        )
    })?;
    let refresh_token = state
        .secrets
        .get(&reference)
        .map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "stored refresh token is unavailable",
            )
        })?
        .expose_secret()
        .to_string();
    let form =
        build_refresh_token_form(&settings.client_id, &settings.client_secret, &refresh_token);
    let grant = post_token_form(&settings, &shop_domain, form).await?;
    let record = store_tokens(&state, claims.tenant_id, &shop_domain, &grant).await?;
    Ok(Json(shop_json(&record)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct LinkBody {
    shop: String,
    project_id: uuid::Uuid,
    chain_id: i64,
}

/// Bind a registered shop to one of the tenant's projects and a
/// chain, which is what the order bridge creates invoices
/// against. Session + Casbin gated (Update, tenant domain); the
/// database refuses a project that belongs to another tenant.
async fn link_shop(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<LinkBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !authorize_tenant(&state.db, &claims, Resource::Shopify, Action::Update).await {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let shop_domain = validate_shop_domain(&body.shop)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "invalid shop domain"))?;
    let linked = state
        .db
        .link_shopify_shop(
            claims.tenant_id,
            &shop_domain,
            body.project_id,
            body.chain_id,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "shop or project not found for this tenant",
            )
        })?;
    Ok(Json(shop_json(&linked)))
}

/// Status data for the JSON surface and the server-rendered
/// page: configuration state plus every registered shop with its
/// bridge outcome counts and recent outcomes.
async fn status_data(
    state: &NodeState,
    tenant_id: uuid::Uuid,
) -> Result<Value, (StatusCode, Json<Value>)> {
    let shops = state
        .db
        .list_shopify_shops(tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut shop_values = Vec::new();
    for shop in &shops {
        let invoices = state
            .db
            .count_shopify_invoices(&shop.shop_domain)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let recent = state
            .db
            .recent_shopify_order_links(&shop.shop_domain, 10)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let mut value = shop_json(shop);
        value["invoicesCreated"] = json!(invoices);
        value["recentOrders"] = json!(recent
            .iter()
            .map(|link| json!({
                "shopifyOrderId": link.shopify_order_id,
                "status": link.status,
                "paymentId": link.payment_id,
                "detail": link.detail,
            }))
            .collect::<Vec<_>>());
        shop_values.push(value);
    }
    Ok(json!({
        "configured": state.shopify.is_some(),
        "shops": shop_values,
    }))
}

async fn status_json(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !authorize_tenant(&state.db, &claims, Resource::Shopify, Action::Read).await {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    Ok(Json(status_data(&state, claims.tenant_id).await?))
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Minimal status page, server-rendered through the same
/// session + Casbin gate as the JSON surface. No new UI
/// framework: one static page shape, values escaped, token
/// values and references never rendered.
async fn status_page(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<axum::response::Html<String>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !authorize_tenant(&state.db, &claims, Resource::Shopify, Action::Read).await {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let data = status_data(&state, claims.tenant_id).await?;
    let configured = data["configured"].as_bool().unwrap_or(false);
    let mut rows = String::new();
    if let Some(shops) = data["shops"].as_array() {
        for shop in shops {
            let text = |key: &str| escape_html(shop[key].as_str().unwrap_or("-"));
            rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                text("shop"),
                text("status"),
                text("scopes"),
                shop["invoicesCreated"],
                shop["linkedProjectId"].as_str().unwrap_or("not linked"),
            ));
        }
    }
    if rows.is_empty() {
        rows = "<tr><td colspan=\"5\">No shops registered yet.</td></tr>".to_string();
    }
    Ok(axum::response::Html(format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <title>Shopify status - SweepRoute</title></head><body>\
         <h1>Shopify integration</h1>\
         <p>App configured: {}</p>\
         <table><thead><tr><th>Shop</th><th>Status</th><th>Scopes</th>\
         <th>Invoices created</th><th>Linked project</th></tr></thead>\
         <tbody>{}</tbody></table></body></html>",
        if configured { "yes" } else { "no" },
        rows
    )))
}
