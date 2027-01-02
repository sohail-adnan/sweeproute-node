//! Shared fiat handler building blocks (packet N-D1
//! dedup): the result/state aliases, the auth extractors,
//! the simple-rail JSON views and the simple-rail mount
//! helper. Split out of `mod.rs` for the module-size
//! ratchet; everything here is re-exported by the parent
//! so the rail files keep reaching it as `super::…`.

use std::sync::Arc;

use axum::{extract::State, http::StatusCode, Json, Router};
use serde_json::{json, Value};

use super::super::session::require_auth;
use super::super::NodeState;
use super::gate;
use crate::auth::SessionClaims;
use crate::rbac::Action;

/// Result of a fiat handler returning a JSON body (the
/// error side is the standard `(StatusCode, Json<Value>)`).
pub(in crate::api) type JsonResult = Result<Json<Value>, (StatusCode, Json<Value>)>;

/// Result of a fiat handler returning a status plus a JSON
/// body (account registration answers).
pub(in crate::api) type CreatedResult =
    Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>;

/// The node state as the fiat handlers receive it.
pub(in crate::api) type NodeArc = Arc<NodeState>;

/// The handlers' state extractor with the node state
/// already filled in: `State(state): St` in a signature.
pub(in crate::api) type St = State<NodeArc>;

/// Axum extractors carrying the session claims for a fiat
/// handler, one per Casbin action (packet N-D1 dedup). The
/// five regional rail files and the SEPA/EMVCo handlers in
/// `rails` used to open with the same two lines —
/// `require_auth` then `gate` — under a long axum
/// signature; the extractor runs that prologue once, here,
/// and the handler signature shrinks to the claims it
/// actually uses. Rejection is the prologue's own error
/// value, so unauthenticated and insufficient-role answers
/// keep their exact status and body.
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

/// Registration answer shared by the simple rails
/// (packet N-D1 dedup): the rail name, the rail's own
/// address fields, then the fields every rail answers the
/// same way. Key order matches the per-rail `json!`
/// literals it replaces.
pub(in crate::api) fn rail_registration_json(
    rail: &str,
    address_fields: Value,
    beneficiary_name: &str,
    currency: &str,
    scope: &str,
    verification: &str,
    fee_reality: &str,
) -> Value {
    let mut object = json!({ "rail": rail });
    if let Value::Object(map) = &mut object {
        if let Value::Object(extra) = address_fields {
            map.extend(extra);
        }
        map.insert("beneficiaryName".to_string(), json!(beneficiary_name));
        map.insert("currency".to_string(), json!(currency));
        map.insert("scope".to_string(), json!(scope));
        map.insert("verification".to_string(), json!(verification));
        map.insert("feeReality".to_string(), json!(fee_reality));
    }
    object
}

/// Payment answer shared by the simple rails (packet
/// N-D1 dedup): the fields every rail answers the same
/// way, with the rail's own address fields in the middle.
/// Key order matches the per-rail `json!` literals it
/// replaces.
#[allow(clippy::too_many_arguments)]
pub(in crate::api) fn rail_payment_json(
    invoice_id: &str,
    rail: &str,
    merchant_id: Option<&str>,
    account_scope: &str,
    address_fields: Value,
    amount_minor: Option<i64>,
    currency: &str,
    fx_rate_ref: Option<&str>,
    state: &crate::emvco_rails::RailPaymentState,
) -> Value {
    let mut object = json!({
        "invoiceId": invoice_id,
        "rail": rail,
        "merchantId": merchant_id,
        "accountScope": account_scope,
    });
    if let Value::Object(map) = &mut object {
        if let Value::Object(extra) = address_fields {
            map.extend(extra);
        }
        map.insert("amountMinor".to_string(), json!(amount_minor));
        map.insert("currency".to_string(), json!(currency));
        map.insert("fxRateRef".to_string(), json!(fx_rate_ref));
        map.insert("state".to_string(), json!(state.as_str()));
        map.insert(
            "confirmationSource".to_string(),
            json!(state.source_label()),
        );
    }
    object
}

/// Mount the eight routes every simple rail shares
/// (packet N-D1 dedup): operator info, account
/// registration, instruction, claim and confirm, plus
/// merchant registration, instruction and confirm, all
/// under `/api/fiat/<base>/` and
/// `/api/fiat/merchant/<base>/`. The handler set is the
/// rail's whole difference.
#[allow(clippy::too_many_arguments)]
pub(in crate::api) fn mount_simple_rail<
    Info,
    InfoT,
    Reg,
    RegT,
    Instr,
    InstrT,
    Claim,
    ClaimT,
    Conf,
    ConfT,
    MReg,
    MRegT,
    MInstr,
    MInstrT,
    MConf,
    MConfT,
>(
    router: Router<Arc<NodeState>>,
    base: &str,
    info: Info,
    register: Reg,
    instruction: Instr,
    claim: Claim,
    confirm: Conf,
    merchant_register: MReg,
    merchant_instruction: MInstr,
    merchant_confirm: MConf,
) -> Router<Arc<NodeState>>
where
    Info: axum::handler::Handler<InfoT, Arc<NodeState>>,
    InfoT: 'static,
    Reg: axum::handler::Handler<RegT, Arc<NodeState>>,
    RegT: 'static,
    Instr: axum::handler::Handler<InstrT, Arc<NodeState>>,
    InstrT: 'static,
    Claim: axum::handler::Handler<ClaimT, Arc<NodeState>>,
    ClaimT: 'static,
    Conf: axum::handler::Handler<ConfT, Arc<NodeState>>,
    ConfT: 'static,
    MReg: axum::handler::Handler<MRegT, Arc<NodeState>>,
    MRegT: 'static,
    MInstr: axum::handler::Handler<MInstrT, Arc<NodeState>>,
    MInstrT: 'static,
    MConf: axum::handler::Handler<MConfT, Arc<NodeState>>,
    MConfT: 'static,
{
    router
        .route(&format!("/api/fiat/{base}/info"), axum::routing::get(info))
        .route(
            &format!("/api/fiat/{base}/accounts"),
            axum::routing::post(register),
        )
        .route(
            &format!("/api/fiat/{base}/instructions"),
            axum::routing::post(instruction),
        )
        .route(
            &format!("/api/fiat/{base}/payments/{{invoice_id}}/claim"),
            axum::routing::post(claim),
        )
        .route(
            &format!("/api/fiat/{base}/payments/{{invoice_id}}/confirm"),
            axum::routing::post(confirm),
        )
        .route(
            &format!("/api/fiat/merchant/{base}/accounts"),
            axum::routing::post(merchant_register),
        )
        .route(
            &format!("/api/fiat/merchant/{base}/instructions"),
            axum::routing::post(merchant_instruction),
        )
        .route(
            &format!("/api/fiat/merchant/{base}/payments/{{invoice_id}}/confirm"),
            axum::routing::post(merchant_confirm),
        )
}
