//! The one data-driven handler skeleton for the regional
//! fiat rails (packet N-D1R): the auth extractors, the
//! shared JSON views, the simple-rail mount helpers and
//! the generic register / instruction handlers. Each
//! regional family (egypt, europe, khqr, spei, gulf) plugs
//! into this skeleton as data — its payload format builder
//! (the registry's SPEC-ONLY declared exceptions in
//! `docs/hand-rolled-registry.toml`, never merged into one
//! another) and its constants — instead of carrying its own
//! copy of the handler scaffolding.
//!
//! Behaviour is unchanged: routes, response shapes, error
//! codes and messages are the per-rail literals and builders
//! passed in here. One deliberate ordering consequence of
//! the extractor shape: the auth extractor runs before the
//! JSON body extractor (axum forces the body-consuming
//! extractor last), so a request that is both unauthenticated
//! and malformed-JSON answers 401/403 instead of the JSON
//! rejection. Handlers whose old order could be preserved
//! keep it (see the per-file notes).

use std::sync::Arc;

use axum::{extract::State, http::StatusCode, Json};
use serde_json::{json, Value};

use super::super::session::require_auth;
use super::super::NodeState;
use super::gate;
use crate::auth::SessionClaims;
use crate::fiat::FiatRouteState;
use crate::rbac::Action;
use crate::sepa_rail::RailAccountScope;

/// The standard handler error value: an HTTP status plus
/// the standard error body.
pub(in crate::api) type HandlerError = (StatusCode, Json<Value>);

/// A fiat helper result with the standard handler error.
pub(in crate::api) type ApiResult<T> = Result<T, HandlerError>;

/// Result of a fiat handler returning a JSON body.
pub(in crate::api) type JsonResult = Result<Json<Value>, HandlerError>;

/// Result of a fiat handler returning a status plus a JSON
/// body (account registration answers).
pub(in crate::api) type CreatedResult = Result<(StatusCode, Json<Value>), HandlerError>;

/// The handlers' state extractor with the node state
/// already filled in: `State(state): St` in a signature.
pub(in crate::api) type St = State<Arc<NodeState>>;

/// Axum extractors carrying the session claims for a fiat
/// handler, one per Casbin action. The regional rail files
/// used to open every handler with the same two lines —
/// `require_auth` then `gate` — under a long axum signature;
/// the extractor runs that prologue once, here, and the
/// handler signature shrinks to the claims it actually uses.
/// Rejection is the prologue's own error value, so
/// unauthenticated and insufficient-role answers keep their
/// exact status and body.
macro_rules! fiat_auth_extractor {
    ($name:ident, $action:expr) => {
        pub(in crate::api) struct $name(pub SessionClaims);

        impl axum::extract::FromRequestParts<Arc<NodeState>> for $name {
            type Rejection = (StatusCode, Json<Value>);

            async fn from_request_parts(
                parts: &mut axum::http::request::Parts,
                state: &Arc<NodeState>,
            ) -> Result<Self, Self::Rejection> {
                let claims = require_auth(state, &parts.headers).await?;
                gate(state, &claims, $action).await?;
                Ok(Self(claims))
            }
        }
    };
}
fiat_auth_extractor!(ReadAuth, Action::Read);
fiat_auth_extractor!(CreateAuth, Action::Create);
fiat_auth_extractor!(UpdateAuth, Action::Update);

/// Merge a rail's own address fields and the shared
/// trailing fields into a base JSON object, preserving
/// key order: base keys, then the address fields, then
/// the shared fields in the order given.
fn merge_json_fields(base: Value, extra: Value, fields: Vec<(&str, Value)>) -> Value {
    let mut object = base;
    if let Value::Object(map) = &mut object {
        if let Value::Object(extra) = extra {
            map.extend(extra);
        }
        for (key, value) in fields {
            map.insert(key.to_string(), value);
        }
    }
    object
}

/// Registration answer shared by the simple rails: the
/// rail name, the rail's own address fields, then the
/// fields every rail answers the same way. Key order
/// matches the per-rail `json!` literals it replaces.
pub(in crate::api) fn rail_registration_json(
    rail: &str,
    address_fields: Value,
    beneficiary_name: &str,
    currency: &str,
    scope: &str,
    verification: &str,
    fee_reality: &str,
) -> Value {
    merge_json_fields(
        json!({ "rail": rail }),
        address_fields,
        vec![
            ("beneficiaryName", json!(beneficiary_name)),
            ("currency", json!(currency)),
            ("scope", json!(scope)),
            ("verification", json!(verification)),
            ("feeReality", json!(fee_reality)),
        ],
    )
}

/// Payment answer shared by the simple rails: the fields
/// every rail answers the same way, with the rail's own
/// address fields in the middle. Key order matches the
/// per-rail `json!` literals it replaces.
#[allow(clippy::too_many_arguments)]
pub(in crate::api) fn rail_payment_json(
    head: (&str, &str, Option<&str>, &str),
    address_fields: Value,
    amount_minor: Option<i64>,
    currency: &str,
    fx_rate_ref: Option<&str>,
    state: &crate::emvco_rails::RailPaymentState,
) -> Value {
    let (invoice_id, rail, merchant_id, account_scope) = head;
    merge_json_fields(
        json!({
            "invoiceId": invoice_id,
            "rail": rail,
            "merchantId": merchant_id,
            "accountScope": account_scope,
        }),
        address_fields,
        vec![
            ("amountMinor", json!(amount_minor)),
            ("currency", json!(currency)),
            ("fxRateRef", json!(fx_rate_ref)),
            ("state", json!(state.as_str())),
            ("confirmationSource", json!(state.source_label())),
        ],
    )
}

/// Info answer shared by the multi-rail packs (Gulf,
/// EMVCo): the per-rail entries plus the confirmation
/// labels every native rail answers.
pub(in crate::api) fn rails_info_json(rails: Vec<Value>) -> Value {
    json!({
        "rails": rails,
        "claimSource": crate::emvco_rails::CONFIRMATION_SOURCE_PAYER_CLAIM,
        "confirmationSource": crate::emvco_rails::CONFIRMATION_SOURCE_OPERATOR,
        "automaticConfirmation": false,
    })
}

/// Info answer shared by the single-rail packs (Egypt,
/// SPEI, KHQR): the one rail with its fee reality, plus
/// the confirmation labels every native rail answers.
pub(in crate::api) fn simple_info_json(rail: &str, fee_reality: &str) -> Value {
    json!({
        "rails": [{ "rail": rail, "feeReality": fee_reality }],
        "claimSource": crate::emvco_rails::CONFIRMATION_SOURCE_PAYER_CLAIM,
        "confirmationSource": crate::emvco_rails::CONFIRMATION_SOURCE_OPERATOR,
        "automaticConfirmation": false,
    })
}

// ── Generic simple-rail handlers ─────────────────────────
//
// The operator/merchant register and instruction handlers
// of the simple rails differ only in per-rail data and
// function pointers: the body parse, the route-state
// registration store, the registration resolution, the
// instruction builder and the payment start. Those
// differences are parameters here; the handler scaffolding
// (region gate, scope choice, not-found answers, the
// CREATED reply) exists exactly once, and the per-rail
// handler functions themselves are generated by
// `simple_rail_handlers!` below so their signatures are
// not copied per rail either.

/// Register one account for a simple rail at the given
/// scope: parse the body at that scope, store the
/// registration, answer CREATED with its JSON view.
pub(in crate::api) fn register_account<Reg, Body>(
    state: &Arc<NodeState>,
    body: &Body,
    scope: RailAccountScope,
    parse: fn(&Body, RailAccountScope) -> Result<Reg, HandlerError>,
    add: for<'a> fn(&'a mut FiatRouteState, Reg) -> &'a Reg,
    render: fn(&Reg) -> Value,
) -> CreatedResult {
    let registration = parse(body, scope)?;
    let mut guard = super::route_state(state)?;
    let stored = add(&mut guard, registration);
    Ok((StatusCode::CREATED, Json(render(stored))))
}

/// Build an instruction against the resolved registration
/// and start tracking the payment. With no merchant id the
/// operator's account and operator scope are used; with
/// one, the resolved registration's own scope is recorded
/// on the payment.
#[allow(clippy::too_many_arguments)]
pub(in crate::api) fn build_instruction<Reg, Body, Instr>(
    state: &Arc<NodeState>,
    region: sweeproute_core::signedconfig::RailRegion,
    merchant_id: Option<String>,
    resolve: for<'a> fn(&'a FiatRouteState, Option<&'a str>) -> Option<&'a Reg>,
    scope_of: fn(&Reg) -> RailAccountScope,
    not_found: &'static str,
    build: fn(&Reg, &Body, RailAccountScope) -> Result<(Value, Instr, Option<i64>), HandlerError>,
    start: fn(&mut FiatRouteState, &Body, Option<String>, RailAccountScope, &Instr, Option<i64>),
    body: &Body,
) -> JsonResult
where
    Reg: Clone,
{
    super::region_gate(state, region)?;
    let mut guard = super::route_state(state)?;
    let registration = resolve(&guard, merchant_id.as_deref())
        .ok_or_else(|| super::super::session::err(StatusCode::NOT_FOUND, not_found))?
        .clone();
    let account_scope = match &merchant_id {
        None => RailAccountScope::Operator,
        Some(_) => scope_of(&registration),
    };
    let (response, instruction, amount_minor) = build(&registration, body, account_scope.clone())?;
    start(
        &mut guard,
        body,
        merchant_id,
        account_scope,
        &instruction,
        amount_minor,
    );
    Ok(Json(response))
}

/// Generate the four register/instruction handlers of one
/// simple rail (operator and merchant scope) from its
/// per-rail data: handler and body names, the two
/// registration parses, the route-state store and view,
/// the region, the two registration resolutions, the
/// registration scope reader, the two not-found messages,
/// the instruction builder and the payment start.
macro_rules! simple_rail_handlers {
    (
        register: $register_fn:ident,
        merchant_register: $merchant_register_fn:ident,
        instruction: $instruction_fn:ident,
        merchant_instruction: $merchant_instruction_fn:ident,
        register_body: $register_body:ty,
        instruction_body: $instruction_body:ty,
        parse_operator: $parse_operator:path,
        parse_merchant: $parse_merchant:path,
        add: $add:path,
        render: $render:path,
        region: $region:expr,
        resolve_operator: $resolve_operator:path,
        resolve_merchant: $resolve_merchant:path,
        scope_of: $scope_of:path,
        operator_not_found: $operator_not_found:expr,
        merchant_not_found: $merchant_not_found:expr,
        build: $build:path,
        start: $start:path,
    ) => {
        async fn $register_fn(
            State(state): St,
            CreateAuth(_claims): CreateAuth,
            Json(body): Json<$register_body>,
        ) -> CreatedResult {
            super::register_account(
                &state,
                &body,
                RailAccountScope::Operator,
                $parse_operator,
                $add,
                $render,
            )
        }

        async fn $merchant_register_fn(
            State(state): St,
            CreateAuth(claims): CreateAuth,
            Json(body): Json<$register_body>,
        ) -> CreatedResult {
            super::register_account(
                &state,
                &body,
                RailAccountScope::Merchant(claims.tenant_id.to_string()),
                $parse_merchant,
                $add,
                $render,
            )
        }

        async fn $instruction_fn(
            State(state): St,
            CreateAuth(_claims): CreateAuth,
            Json(body): Json<$instruction_body>,
        ) -> JsonResult {
            super::build_instruction(
                &state,
                $region,
                None,
                $resolve_operator,
                $scope_of,
                $operator_not_found,
                $build,
                $start,
                &body,
            )
        }

        async fn $merchant_instruction_fn(
            State(state): St,
            CreateAuth(claims): CreateAuth,
            Json(body): Json<$instruction_body>,
        ) -> JsonResult {
            super::build_instruction(
                &state,
                $region,
                Some(claims.tenant_id.to_string()),
                $resolve_merchant,
                $scope_of,
                $merchant_not_found,
                $build,
                $start,
                &body,
            )
        }
    };
}
pub(in crate::api) use simple_rail_handlers;
