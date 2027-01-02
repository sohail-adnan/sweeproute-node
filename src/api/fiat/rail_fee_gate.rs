//! The Family B fee gate (feature `fiat`): the shared
//! $1 + 1% platform-fee discipline for the native rails
//! whose payments live in the route state (KHQR, Europe,
//! SPEI, Egypt, Gulf, EMVCo, SEPA statement matches) — the
//! rails Family A's DB-invoice gate could not reach.
//!
//! Why these rails were ungated until now (Sohail's
//! decision of 2027-01-01: valuation follow-up first, then
//! the gate): a Family A invoice carries its USD value on
//! the row, locked at creation, so its fee is computable at
//! confirm time. A rail payment record carries only the
//! fiat minor amount, its currency and an optional
//! `fx_rate_ref` — a reference to a stored FX rate that no
//! code ever resolved. Without a USD valuation there was
//! nothing to compute 1% on, so the records were built
//! carrying the amount and the reference "for the operator
//! fee pull" and the pull itself was left to a later
//! packet. This module is that packet:
//!
//! - Valuation lives in shared core
//!   (`sweeproute_core::fees::usd_value_micros`): the
//!   payment's own confirmed amount, at its stored rate
//!   (resolved here from the route state's FX store, the
//!   ECB/Frankfurter facts the operator fetched), with the
//!   rail's own minor-unit scale. No stored rate, or a rate
//!   with no USD leg, fails closed — the payment parks in
//!   `fee_owed` rather than confirming ungated.
//! - The fee is core's `platform_fee_for_usd_value` on the
//!   platform default terms (USD 1.00 + 1%), the same terms
//!   Family A pulls on.
//! - The pull itself is the Family A recorder
//!   (`crate::api::wallet_registry::ensure_rail_fee_pulled`):
//!   operator main wallet, deduped by invoice id, durable
//!   before the gate returns. On failure the handler parks
//!   `fee_owed` (visible in every read, audited once on the
//!   transition) and answers 503; a later attempt whose
//!   pull succeeds confirms from `fee_owed` — exactly one
//!   pull, never a double charge.
//! - Builds without the wallet registry have no fee wallet
//!   at all and confirm as before, exactly like Family A.
//!
//! Every Family B confirm handler is a thin call into
//! the one gate below through its [`ConfirmOps`] wiring
//! (packet N-D1R), so the discipline exists exactly once.

use std::sync::Arc;

use axum::{http::StatusCode, Json};
use serde_json::{json, Value};
use uuid::Uuid;

use super::super::session::err;
use super::super::NodeState;
use super::route_state;
use crate::auth::SessionClaims;
use crate::emvco_rails::RailPaymentState;
use crate::fiat::FiatRouteState;
use crate::fx_quotes::FxRate;

/// Everything the gate needs to value and fee one rail
/// payment, snapshotted from its record (plus the stored
/// FX rate its `fx_rate_ref` names) before the route-state
/// lock is dropped.
pub(super) struct RailPaymentSnapshot {
    /// Rail wire label (`khqr`, `spei`, a Gulf rail name,
    /// an EMVCo rail name, `sepa`, ...), for the audit row.
    pub rail: String,
    /// The rail invoice id the fee pull names.
    pub invoice_id: String,
    /// The merchant the payment belongs to, when it has one.
    pub merchant_id: Option<String>,
    /// Fiat amount in minor units, when the payment carried
    /// one. `None` (or non-positive) can never be valued, so
    /// the gate fails closed for it.
    pub amount_minor: Option<i64>,
    /// ISO 4217 alphabetic currency of the payment.
    pub currency: String,
    /// The rail's own minor-unit scale (fraction digits of
    /// the currency on that rail: 0 for KHR/VND, 3 for KWD,
    /// 2 for the rest), from the rail module's own table.
    pub fraction_digits: u8,
    /// The stored FX rate the payment's `fx_rate_ref`
    /// resolved to, when one was stored.
    pub fx_rate: Option<FxRate>,
}

/// The per-record facts the gate wiring needs. Implemented
/// once per rail payment record type below, so the twelve
/// confirm handlers share the one gate implementation
/// instead of copying it.
pub(super) trait RailPaymentRecord {
    /// The confirmation state machine, for parking and
    /// confirming.
    fn state_mut(&mut self) -> &mut RailPaymentState;
    /// The stored FX rate reference the record carries.
    fn fx_rate_ref(&self) -> Option<&str>;
    /// The merchant id of the record's account scope, when
    /// the payment is a merchant's.
    fn scope_merchant_id(&self) -> Option<&str>;
    /// The rail wire label for the audit row (`khqr`, a
    /// Gulf rail name, an EMVCo rail name, ...).
    fn rail_label(&self) -> String;
    /// Snapshot the record for the gate, with its resolved
    /// stored FX rate.
    fn fee_snapshot(&self, invoice_id: &str, fx_rate: Option<FxRate>) -> RailPaymentSnapshot;
}

/// Resolve a record's `fx_rate_ref` against the route
/// state's FX store: the stored rate the payment was
/// quoted at, or `None` when no rate was stored under
/// that reference (the gate then fails closed for any
/// non-USD payment).
pub(super) fn resolve_fx_rate(
    guard: &mut FiatRouteState,
    rate_ref: Option<&str>,
) -> Option<FxRate> {
    rate_ref.and_then(|reference| guard.fx_store().get(reference).cloned())
}

macro_rules! rail_record {
    ($record:ty, $r:ident, $currency:expr, $digits:expr, $label:expr) => {
        impl RailPaymentRecord for $record {
            fn state_mut(&mut self) -> &mut RailPaymentState {
                &mut self.state
            }

            fn fx_rate_ref(&self) -> Option<&str> {
                self.fx_rate_ref.as_deref()
            }

            fn scope_merchant_id(&self) -> Option<&str> {
                self.account_scope.merchant_id()
            }

            fn rail_label(&self) -> String {
                let $r = self;
                $label
            }

            fn fee_snapshot(
                &self,
                invoice_id: &str,
                fx_rate: Option<FxRate>,
            ) -> RailPaymentSnapshot {
                let $r = self;
                RailPaymentSnapshot {
                    rail: self.rail_label(),
                    invoice_id: invoice_id.to_string(),
                    merchant_id: $r.merchant_id.clone(),
                    amount_minor: $r.amount_minor,
                    currency: $currency,
                    fraction_digits: $digits,
                    fx_rate,
                }
            }
        }
    };
}

rail_record!(
    crate::fiat::EmvcoPaymentRecord,
    record,
    record.currency.to_string(),
    record.rail.fraction_digits(),
    record.rail.as_str().to_string()
);
rail_record!(
    crate::fiat::khqr::KhqrPaymentRecord,
    record,
    record.currency.to_string(),
    crate::khqr_rail::KhqrCurrency::from_wire(record.currency)
        .map(|currency| currency.fraction_digits())
        .unwrap_or(2),
    "khqr".to_string()
);
rail_record!(
    crate::fiat::europe::EuropePaymentRecord,
    record,
    record.currency.clone(),
    2,
    record.kind.wire_name().to_string()
);
rail_record!(
    crate::fiat::spei::SpeiPaymentRecord,
    record,
    "MXN".to_string(),
    2,
    "spei".to_string()
);
rail_record!(
    crate::fiat::egypt::EgyptPaymentRecord,
    record,
    "EGP".to_string(),
    2,
    "egypt".to_string()
);
rail_record!(
    crate::fiat::gulf::GulfPaymentRecord,
    record,
    record.currency.clone(),
    crate::gulf_rail::GulfRail::from_wire(&record.rail)
        .map(|rail| rail.fraction_digits() as u8)
        .unwrap_or(2),
    record.rail.clone()
);

/// How one rail's records are rendered and missed: the
/// payment JSON builder and the not-found message, bundled
/// so the gate helpers take one view parameter.
pub(super) struct RailView<R> {
    /// The not-found message for this rail's payments.
    pub not_found: &'static str,
    /// The payment JSON builder (`fn(invoice_id, record)`).
    pub render: fn(&str, &R) -> Value,
}

/// One rail's record access, bundled: the view plus the
/// route-state accessors the gate helpers re-run after the
/// pull (parking and confirming re-lock the route state).
pub(super) struct RailAccess<'a, R> {
    /// Rendering and the not-found message.
    pub view: &'a RailView<R>,
    /// Mutable record lookup by invoice id.
    pub get_mut:
        &'a (dyn for<'b> Fn(&'b mut FiatRouteState, &str) -> Option<&'b mut R> + Send + Sync + 'a),
    /// Shared record lookup by invoice id.
    pub get: &'a (dyn for<'b> Fn(&'b FiatRouteState, &str) -> Option<&'b R> + Send + Sync + 'a),
}

/// The operator's scope rule, shared by every operator
/// confirm handler: a merchant-scope payment is the
/// merchant's to confirm, never the operator's.
pub(super) fn operator_only<R: RailPaymentRecord>(
    record: &R,
) -> Result<Option<String>, (StatusCode, Json<Value>)> {
    if record.scope_merchant_id().is_some() {
        return Err(err(
            StatusCode::FORBIDDEN,
            "merchant-scope payment: the merchant confirms, not the operator".to_string(),
        ));
    }
    Ok(None)
}

/// One rail's claim/confirm wiring as data (packet N-D1R):
/// the view (payment JSON builder + not-found message) and
/// the two route-state accessors. The claim, operator
/// confirm and merchant confirm handlers of every regional
/// rail are the three methods below; a rail file only names
/// its facts in a `ConfirmOps` constant (see `confirm_ops!`).
pub(super) struct ConfirmOps<R: RailPaymentRecord> {
    /// Rendering and the not-found message.
    pub view: RailView<R>,
    /// Mutable record lookup by invoice id.
    pub get_mut: for<'a> fn(&'a mut FiatRouteState, &str) -> Option<&'a mut R>,
    /// Shared record lookup by invoice id.
    pub get: for<'a> fn(&'a FiatRouteState, &str) -> Option<&'a R>,
}

impl<R: RailPaymentRecord> ConfirmOps<R> {
    /// The view rebuilt field by field (both fields are
    /// plain data), so the methods can hand it to the gate
    /// helpers by value without a bound on `R`.
    fn view(&self) -> RailView<R> {
        RailView {
            not_found: self.view.not_found,
            render: self.view.render,
        }
    }

    /// Record a payer-submitted reference on one payment:
    /// the response state is `claimed` with the claim
    /// label — never `confirmed`. Shared by every rail
    /// whose claim handler is this exact shape.
    pub(super) fn claim(
        &self,
        state: &Arc<NodeState>,
        invoice_id: &str,
        payer_reference: &str,
    ) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
        let mut guard = route_state(state)?;
        let record = (self.get_mut)(&mut guard, invoice_id)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, self.view.not_found.to_string()))?;
        record
            .state_mut()
            .submit_payer_reference(payer_reference)
            .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
        let record = (self.get)(&guard, invoice_id)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, self.view.not_found.to_string()))?;
        Ok(Json((self.view.render)(invoice_id, record)))
    }

    /// Confirm one of the operator's own payments through
    /// the fee gate (merchant-scope payments are refused
    /// by the operator scope rule).
    pub(super) async fn operator(
        &self,
        state: &Arc<NodeState>,
        claims: &SessionClaims,
        invoice_id: &str,
    ) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
        run_gated_confirm(
            state,
            claims,
            invoice_id,
            self.view(),
            self.get_mut,
            self.get,
            operator_only,
        )
        .await
    }

    /// Confirm one of the calling merchant's own payments
    /// through the fee gate (another tenant's payment is
    /// refused with the rails' shared refusal message).
    pub(super) async fn merchant(
        &self,
        state: &Arc<NodeState>,
        claims: &SessionClaims,
        invoice_id: &str,
    ) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
        let merchant_id = claims.tenant_id.to_string();
        run_gated_confirm(
            state,
            claims,
            invoice_id,
            self.view(),
            self.get_mut,
            self.get,
            |record: &R| {
                if record.scope_merchant_id() != Some(merchant_id.as_str()) {
                    return Err(err(
                        StatusCode::FORBIDDEN,
                        "not the merchant's own rail payment",
                    ));
                }
                Ok(Some(merchant_id.clone()))
            },
        )
        .await
    }
}

/// Generate one rail's claim body type, its `ConfirmOps`
/// constant and its three claim/confirm handlers from the
/// rail's data: the handler and body names, the record
/// type, the not-found message, the payment JSON builder
/// and the two route-state accessors. The handler bodies
/// exist exactly once, in `ConfirmOps` above; Europe's
/// kind-filtered confirms call `run_gated_confirm`
/// directly and do not use this macro.
macro_rules! confirm_ops {
    (
        ops: $ops:ident,
        claim_body: $claim_body:ident,
        claim: $claim_fn:ident,
        confirm: $confirm_fn:ident,
        merchant_confirm: $merchant_confirm_fn:ident,
        record: $record:ty,
        not_found: $not_found:expr,
        render: $render:path,
        get_mut: $get_mut:path,
        get: $get:path,
    ) => {
        #[derive(Debug, Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        pub(super) struct $claim_body {
            payer_reference: String,
        }

        const $ops: super::rail_fee_gate::ConfirmOps<$record> = super::rail_fee_gate::ConfirmOps {
            view: super::rail_fee_gate::RailView {
                not_found: $not_found,
                render: $render,
            },
            get_mut: $get_mut,
            get: $get,
        };

        /// Record a payer-submitted reference. The response
        /// state is `claimed` with the claim label — never
        /// `confirmed`.
        async fn $claim_fn(
            State(state): St,
            UpdateAuth(_claims): UpdateAuth,
            Path(invoice_id): Path<String>,
            Json(body): Json<$claim_body>,
        ) -> JsonResult {
            $ops.claim(&state, &invoice_id, &body.payer_reference)
        }

        /// Confirm a payment as the operator, from the
        /// operator's own bank app or statement.
        /// Merchant-scope payments are refused here: the
        /// merchant confirms those himself.
        async fn $confirm_fn(
            State(state): St,
            UpdateAuth(claims): UpdateAuth,
            Path(invoice_id): Path<String>,
        ) -> JsonResult {
            $ops.operator(&state, &claims, &invoice_id).await
        }

        /// Confirm a merchant-scope payment as the merchant
        /// himself.
        async fn $merchant_confirm_fn(
            State(state): St,
            UpdateAuth(claims): UpdateAuth,
            Path(invoice_id): Path<String>,
        ) -> JsonResult {
            $ops.merchant(&state, &claims, &invoice_id).await
        }
    };
}
pub(super) use confirm_ops;

/// The one gated confirmation every Family B confirm
/// handler runs: snapshot the payment (the scope rule
/// decides whose confirmation this is, and refuses across
/// scopes), run the fee gate, then either park the payment
/// in `fee_owed` with a 503 or confirm it with the recorded
/// pull beside the payment JSON.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_gated_confirm<R: RailPaymentRecord>(
    state: &Arc<NodeState>,
    claims: &SessionClaims,
    invoice_id: &str,
    view: RailView<R>,
    get_mut: impl for<'a> Fn(&'a mut FiatRouteState, &str) -> Option<&'a mut R> + Send + Sync,
    get: impl for<'a> Fn(&'a FiatRouteState, &str) -> Option<&'a R> + Send + Sync,
    scope: impl FnOnce(&R) -> Result<Option<String>, (StatusCode, Json<Value>)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (snapshot, owner) = {
        let mut guard = route_state(state)?;
        let (owner, fx_ref) = {
            let record = get(&guard, invoice_id)
                .ok_or_else(|| err(StatusCode::NOT_FOUND, view.not_found.to_string()))?;
            (scope(record)?, record.fx_rate_ref().map(str::to_string))
        };
        let fx_rate = resolve_fx_rate(&mut guard, fx_ref.as_deref());
        let record = get(&guard, invoice_id)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, view.not_found.to_string()))?;
        (record.fee_snapshot(invoice_id, fx_rate), owner)
    };
    let access = RailAccess {
        view: &view,
        get_mut: &get_mut,
        get: &get,
    };
    match gate(state, claims.tenant_id, &claims.email, &snapshot).await {
        Err(reason) => Err(park_response(
            state,
            &snapshot,
            &reason,
            claims.tenant_id,
            &claims.email,
            &access,
        )
        .await),
        Ok(pull) => confirm_response(state, invoice_id, pull, owner, &access),
    }
}

/// Run the fee gate for one rail payment. `Ok` carries the
/// recorded pull outcome (or `None` in builds without the
/// wallet registry, which have no fee wallet and confirm as
/// before — the Family A rule). `Err` carries the reason
/// the pull could not be recorded; the caller parks the
/// payment in `fee_owed` and answers 503.
#[cfg(all(feature = "fiat", feature = "wallet-registry"))]
pub(super) async fn gate(
    state: &NodeState,
    tenant_id: Uuid,
    actor: &str,
    snapshot: &RailPaymentSnapshot,
) -> Result<Option<Value>, String> {
    gate_pull(state, tenant_id, actor, snapshot).map(Some)
}

/// The `fiat.fee_pull_failed` audit row for one parked
/// payment, written by the parking path only when the
/// payment actually transitions into `fee_owed` — repeated
/// failed retries never spam the audit log, exactly the DB
/// invoices' rule. The SEPA statement match has no parked
/// record of its own, so its caller writes this row for
/// each match it refuses to confirm.
pub(super) async fn audit_fee_owed(
    state: &NodeState,
    tenant_id: Uuid,
    actor: &str,
    snapshot: &RailPaymentSnapshot,
    reason: &str,
) {
    let _ = state
        .db
        .write_audit(
            tenant_id,
            None,
            "fiat.fee_pull_failed",
            json!({
                "railInvoiceId": snapshot.invoice_id,
                "rail": snapshot.rail,
                "merchantId": snapshot.merchant_id,
                "actor": actor,
                "reason": reason,
            }),
        )
        .await;
}

/// Builds without the wallet registry: no fee wallet
/// exists, so there is nothing to pull against and the
/// payment confirms as before (mirrors Family A).
#[cfg(not(all(feature = "fiat", feature = "wallet-registry")))]
pub(super) async fn gate(
    _state: &NodeState,
    _tenant_id: Uuid,
    _actor: &str,
    _snapshot: &RailPaymentSnapshot,
) -> Result<Option<Value>, String> {
    Ok(None)
}

/// Value the payment in shared core, compute its fee in
/// shared core, and pull it through the one recorder.
#[cfg(all(feature = "fiat", feature = "wallet-registry"))]
fn gate_pull(
    state: &NodeState,
    tenant_id: Uuid,
    actor: &str,
    snapshot: &RailPaymentSnapshot,
) -> Result<Value, String> {
    let amount_minor = snapshot.amount_minor.filter(|amount| *amount > 0).ok_or_else(|| {
        format!(
            "the {} payment carries no amount: without a confirmed amount there is no USD valuation, so the platform fee cannot be computed",
            snapshot.rail
        )
    })?;
    let pair = match &snapshot.fx_rate {
        Some(rate) => Some(
            sweeproute_core::fees::FxPairRate::new(
                &rate.base_currency,
                &rate.quote_currency,
                &rate.rate.to_string(),
            )
            .map_err(|e| e.to_string())?,
        ),
        None => None,
    };
    let usd_micros = sweeproute_core::fees::usd_value_micros(
        amount_minor as u128,
        snapshot.fraction_digits,
        &snapshot.currency,
        pair.as_ref(),
    )
    .map_err(|e| e.to_string())?;
    let terms = sweeproute_core::signedconfig::PLATFORM_DEFAULT_TERMS;
    let fee = sweeproute_core::fees::platform_fee_for_usd_value(
        usd_micros,
        terms.flat_micros,
        terms.platform_bps,
    )
    .map_err(|e| e.to_string())?;
    let fee_minor = u64::try_from(fee).map_err(|_| "fee amount overflow".to_string())?;
    // The stored rate the pull is recorded at: the payment's
    // own stored rate when it has one; for a merchant-scope
    // USD payment (no conversion happened) the definitional
    // identity rate, because a merchant fiat pull must name
    // its rate. An operator-scope USD pull is denominated
    // in the wallet currency and carries none.
    let fx = match &snapshot.fx_rate {
        Some(rate) => Some(crate::wallet_registry::StoredFxRate {
            provider: rate.provider.clone(),
            rate_date: rate.rate_date.clone(),
            fetched_at: rate.fetched_at_unix.max(0) as u64,
            rate: rate.rate.to_string(),
        }),
        None if snapshot.merchant_id.is_some() => Some(crate::wallet_registry::StoredFxRate {
            provider: "identity".to_string(),
            rate_date: String::new(),
            fetched_at: 0,
            rate: "1".to_string(),
        }),
        None => None,
    };
    super::super::wallet_registry::ensure_rail_fee_pulled(
        state,
        actor,
        tenant_id,
        snapshot.merchant_id.clone(),
        &snapshot.invoice_id,
        fee_minor,
        fx,
    )
}

/// Park a payment whose fee pull failed and build the 503
/// answer: the payment JSON in its visible `fee_owed`
/// state, with the pull outcome beside it — the Family A
/// shape. Only the transition into `fee_owed` is audited
/// ([`audit_fee_owed`]); an already parked payment answers
/// the same way without a second audit row.
#[allow(clippy::too_many_arguments)]
pub(super) async fn park_response<R: RailPaymentRecord>(
    state: &Arc<NodeState>,
    snapshot: &RailPaymentSnapshot,
    reason: &str,
    tenant_id: Uuid,
    actor: &str,
    access: &RailAccess<'_, R>,
) -> (StatusCode, Json<Value>) {
    let view = access.view;
    let invoice_id = &snapshot.invoice_id;
    let parked = (|| -> Option<(bool, Value)> {
        let mut guard = route_state(state).ok()?;
        let record = (access.get_mut)(&mut guard, invoice_id)?;
        let transitioned = record.state_mut().park_fee_owed().unwrap_or(false);
        let record = (access.get)(&guard, invoice_id)?;
        Some((transitioned, (view.render)(invoice_id, record)))
    })();
    match parked {
        Some((transitioned, mut value)) => {
            if transitioned {
                audit_fee_owed(state, tenant_id, actor, snapshot, reason).await;
            }
            if let Some(fields) = value.as_object_mut() {
                fields.insert(
                    "feePull".to_string(),
                    json!({ "recorded": false, "error": reason }),
                );
            }
            (StatusCode::SERVICE_UNAVAILABLE, Json(value))
        }
        None => err(StatusCode::NOT_FOUND, view.not_found.to_string()),
    }
}

/// Confirm a payment whose fee gate passed and build the
/// answer, with the recorded pull outcome beside it.
/// `owner` is the merchant id for a merchant-scope
/// confirmation, `None` for the operator's own.
#[allow(clippy::too_many_arguments)]
pub(super) fn confirm_response<R: RailPaymentRecord>(
    state: &Arc<NodeState>,
    invoice_id: &str,
    pull: Option<Value>,
    owner: Option<String>,
    access: &RailAccess<'_, R>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let view = access.view;
    let mut guard = route_state(state)?;
    let record = (access.get_mut)(&mut guard, invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, view.not_found.to_string()))?;
    let transition = match owner {
        Some(merchant_id) => record
            .state_mut()
            .confirm_by_account_owner(Some(merchant_id)),
        None => record.state_mut().confirm_by_operator(),
    };
    transition.map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let record = (access.get)(&guard, invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, view.not_found.to_string()))?;
    let mut value = (view.render)(invoice_id, record);
    if let (Some(pull), Some(fields)) = (pull, value.as_object_mut()) {
        fields.insert("feePull".to_string(), pull);
    }
    Ok(Json(value))
}
