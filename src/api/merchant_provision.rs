//! Operator merchant provisioning (`POST /api/merchants`, MT-2).
//!
//! One operator action, one database transaction: creates the merchant
//! tenant (`mode = 'merchant'`, inheriting `operator_collector`), the
//! `root` owner user with a password-reset token queued via `email_outbox`,
//! the first project (API key returned once, webhook secret stored via
//! `state.secrets`), the tenant's default Casbin policies via the MT-1
//! adapter (omitting D5 node-scope resources), the initial merchant
//! wallet-registry entry (when the recipient address maps to a supported
//! chain), and `merchant.provisioned` audit rows in both tenants.

use std::sync::Arc;

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sweeproute_core::evm::{format_eip55, parse_address};
use tokio::sync::Mutex;
use uuid::Uuid;

use super::session::{delete_secret_ref, err, require_auth};
use super::{random_hex, sha256_hex, NodeState};
use crate::db::{DbTx, NodeDb};

const PASSWORD_RESET_TTL_MINUTES: i64 = 60;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProvisionMerchantReq {
    name: String,
    owner_email: String,
    project_name: String,
    recipient_address: String,
}

fn db_conflict_or_500(e: impl std::fmt::Display) -> (StatusCode, Json<Value>) {
    let msg = e.to_string();
    if msg.contains("duplicate key value violates unique constraint") {
        return err(StatusCode::CONFLICT, "email or merchant already exists");
    }
    err(StatusCode::INTERNAL_SERVER_ERROR, msg)
}

#[cfg(all(feature = "fiat", feature = "wallet-registry"))]
fn resolve_evm_chain(state: &NodeState) -> Option<crate::wallet_registry::ChainKind> {
    if state.factories.contains_key(&8453) || state.factories.contains_key(&84532) {
        Some(crate::wallet_registry::ChainKind::Base)
    } else if state.factories.contains_key(&56) || state.factories.contains_key(&97) {
        Some(crate::wallet_registry::ChainKind::Bsc)
    } else if state.factories.is_empty() {
        Some(crate::wallet_registry::ChainKind::Base)
    } else {
        None
    }
}

pub(super) async fn provision_merchant(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<ProvisionMerchantReq>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_provisioning(&state.db, &claims).await {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }

    let name = body.name.trim();
    let project_name = body.project_name.trim();
    let owner_email = body.owner_email.trim().to_lowercase();
    if name.is_empty() || project_name.is_empty() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "name and projectName are required",
        ));
    }
    if owner_email.is_empty() || !owner_email.contains('@') {
        return Err(err(StatusCode::BAD_REQUEST, "valid ownerEmail is required"));
    }

    let recipient = format_eip55(
        &parse_address(&body.recipient_address)
            .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?,
    );
    if recipient.to_lowercase() == "0x0000000000000000000000000000000000000000" {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "recipientAddress cannot be zero",
        ));
    }

    let operator_tenant = state
        .db
        .get_tenant(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "operator tenant not found"))?;

    let api_key = format!("sr_live_{}", random_hex(24));
    let api_key_hash = sha256_hex(&api_key);
    let reset_token = random_hex(32);
    let reset_token_hash = sha256_hex(&reset_token);
    let webhook_secret = secrecy::SecretString::from(format!("whsec_{}", random_hex(24)));
    let (webhook_ref, webhook_fingerprint) = state
        .secrets
        .put(&format!("webhook-{}", Uuid::new_v4()), &webhook_secret)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let raw_tx = match state.db.begin().await {
        Ok(tx) => tx,
        Err(e) => {
            delete_secret_ref(&state, webhook_ref.as_str());
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
        }
    };
    let tx = Arc::new(Mutex::new(raw_tx));

    let res = provision_in_tx(
        &state,
        &claims,
        &tx,
        name,
        &owner_email,
        project_name,
        &recipient,
        &operator_tenant.operator_collector,
        webhook_ref.as_str(),
        &webhook_fingerprint,
        &api_key_hash,
        &reset_token,
        &reset_token_hash,
    )
    .await;

    let out = match res {
        Ok(out) => out,
        Err(e) => {
            drop(tx);
            delete_secret_ref(&state, webhook_ref.as_str());
            return Err(e);
        }
    };

    let raw_tx = if let Ok(mutex) = Arc::try_unwrap(tx) {
        mutex.into_inner()
    } else {
        delete_secret_ref(&state, webhook_ref.as_str());
        return Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "provisioning transaction still held",
        ));
    };
    if let Err(e) = raw_tx.commit().await {
        delete_secret_ref(&state, webhook_ref.as_str());
        return Err(db_conflict_or_500(e));
    }

    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    if let Some(ref entry) = out.wallet_entry {
        if let Ok(mut guard) = state.wallet_registry.lock() {
            let now = crate::signed_config::unix_now();
            let _ = guard.register(&claims.email, entry.clone(), now);
        }
    }

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "tenant": out.tenant,
            "owner": {
                "id": out.owner_id,
                "email": owner_email,
                "role": "root",
            },
            "project": out.project,
            "apiKey": api_key,
            "walletEntry": out.wallet_entry,
            "walletSkippedReason": out.wallet_skipped_reason,
            "message": "Merchant provisioned. Save the API key now; it is shown once. A password-setup link was queued for the owner.",
        })),
    ))
}

pub(super) async fn list_projects(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let Ok(role) = claims.role.parse::<crate::rbac::Role>() else {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    };
    let list = if role.is_tenant_scoped() {
        let domain = crate::rbac::tenant_domain(claims.tenant_id);
        if !crate::rbac::authorize(
            &state.db,
            &claims,
            crate::rbac::Resource::Project,
            crate::rbac::Action::Read,
            &domain,
        )
        .await
        {
            return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
        }
        let node_scope = state
            .db
            .is_node_scope_tenant(claims.tenant_id)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        if node_scope {
            state
                .db
                .list_projects_in_node(claims.tenant_id)
                .await
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        } else {
            state
                .db
                .list_projects(claims.tenant_id)
                .await
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        }
    } else {
        let all = state
            .db
            .list_projects(claims.tenant_id)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let mut visible = Vec::new();
        for project in all {
            let Some(domain) = crate::rbac::domain_for_project(&claims, project.id) else {
                continue;
            };
            if crate::rbac::authorize(
                &state.db,
                &claims,
                crate::rbac::Resource::Project,
                crate::rbac::Action::Read,
                &domain,
            )
            .await
            {
                visible.push(project);
            }
        }
        if visible.is_empty() {
            return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
        }
        visible
    };
    Ok(Json(json!({ "projects": list })))
}

pub(super) async fn get_project(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    axum::extract::Path(project_id): axum::extract::Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let Some(domain) = crate::rbac::domain_for_project(&claims, project_id) else {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    };
    if !crate::rbac::authorize(
        &state.db,
        &claims,
        crate::rbac::Resource::Project,
        crate::rbac::Action::Read,
        &domain,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let Ok(role) = claims.role.parse::<crate::rbac::Role>() else {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    };
    let node_scope = role.is_tenant_scoped()
        && state
            .db
            .is_node_scope_tenant(claims.tenant_id)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let project = if node_scope {
        state
            .db
            .get_project_in_node(claims.tenant_id, project_id)
            .await
    } else {
        state.db.get_project(claims.tenant_id, project_id).await
    }
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .ok_or_else(|| err(StatusCode::NOT_FOUND, "project not found"))?;
    Ok(Json(json!({ "project": project })))
}

struct ProvisionOutcome {
    tenant: crate::db::TenantRecord,
    owner_id: Uuid,
    project: crate::db::ProjectRecord,
    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    wallet_entry: Option<crate::wallet_registry::WalletEntry>,
    #[cfg(not(all(feature = "fiat", feature = "wallet-registry")))]
    wallet_entry: Option<Value>,
    wallet_skipped_reason: Option<String>,
}

#[allow(clippy::too_many_arguments)]
async fn provision_in_tx(
    state: &NodeState,
    claims: &crate::auth::SessionClaims,
    tx: &DbTx,
    name: &str,
    owner_email: &str,
    project_name: &str,
    recipient: &str,
    operator_collector: &str,
    webhook_ref: &str,
    webhook_fingerprint: &str,
    api_key_hash: &str,
    reset_token: &str,
    reset_token_hash: &str,
) -> Result<ProvisionOutcome, (StatusCode, Json<Value>)> {
    let (tenant, owner_id, project) = {
        let mut guard = tx.lock().await;
        let tenant = NodeDb::create_tenant_tx(&mut guard, name, "merchant", operator_collector)
            .await
            .map_err(db_conflict_or_500)?;
        let owner_id = NodeDb::create_user_tx(&mut guard, tenant.id, owner_email, "", "root")
            .await
            .map_err(db_conflict_or_500)?;
        NodeDb::create_password_reset_token_tx(
            &mut guard,
            tenant.id,
            owner_id,
            reset_token_hash,
            PASSWORD_RESET_TTL_MINUTES,
        )
        .await
        .map_err(db_conflict_or_500)?;
        NodeDb::enqueue_email_tx(
            &mut guard,
            "password_reset",
            owner_email,
            json!({
                "token": reset_token,
                "resetPath": format!("/forgot-password?token={reset_token}"),
                "expiresMinutes": PASSWORD_RESET_TTL_MINUTES.to_string(),
            }),
        )
        .await
        .map_err(db_conflict_or_500)?;
        let project = NodeDb::create_project_tx(
            &mut guard,
            tenant.id,
            project_name,
            recipient,
            "merchant_absorbs",
            None,
            webhook_ref,
            webhook_fingerprint,
            api_key_hash,
            0,
        )
        .await
        .map_err(db_conflict_or_500)?;
        (tenant, owner_id, project)
    };

    crate::rbac::seed_merchant_tenant_defaults_tx(&state.db, Arc::clone(tx), tenant.id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    let (wallet_entry, wallet_skipped_reason) = {
        if let Some(chain) = resolve_evm_chain(state) {
            let currency = match chain {
                crate::wallet_registry::ChainKind::Bsc => "USDT",
                _ => "USDC",
            };
            let entry = crate::wallet_registry::WalletEntry {
                id: format!("m-{}-{}", project.id.simple(), chain.as_str()),
                scope: crate::wallet_registry::WalletScope::merchant(
                    tenant.id,
                    project.id.to_string(),
                ),
                kind: crate::wallet_registry::WalletKind::Stablecoin { chain },
                identifier: recipient.to_string(),
                currency: currency.to_string(),
                status: crate::wallet_registry::WalletStatus::Unverified,
                verification: crate::wallet_registry::Verification::None,
                limit_minor: None,
                allowance_cap_minor: None,
                allowance_remaining_minor: None,
                allowance_reporting_enabled: false,
                fee_sweep_threshold_minor: None,
                fee_sweep_hard_cap_minor: None,
                policy_epoch: 0,
            };
            let mut guard = tx.lock().await;
            NodeDb::upsert_wallet_registry_entry_tx(&mut guard, &entry)
                .await
                .map_err(db_conflict_or_500)?;
            let next_seq = NodeDb::next_wallet_registry_audit_seq_tx(&mut guard)
                .await
                .map_err(db_conflict_or_500)?;
            let now = crate::signed_config::unix_now();
            let audit_entry = crate::wallet_registry::RegistryAuditEntry {
                seq: next_seq,
                tenant_id: Some(tenant.id),
                actor: claims.email.clone(),
                action: "wallet.register".to_string(),
                wallet_id: entry.id.clone(),
                at: now,
                detail: format!("registered {}", entry.identifier),
            };
            NodeDb::insert_wallet_registry_audit_tx(&mut guard, &audit_entry)
                .await
                .map_err(db_conflict_or_500)?;
            (Some(entry), None)
        } else {
            (
                None,
                Some("recipient address network has no supported chain configured".to_string()),
            )
        }
    };

    #[cfg(not(all(feature = "fiat", feature = "wallet-registry")))]
    let (wallet_entry, wallet_skipped_reason) = (
        None,
        Some("wallet-registry feature is not enabled in this build".to_string()),
    );

    let audit_details = json!({
        "tenantId": tenant.id,
        "ownerId": owner_id,
        "projectId": project.id,
    });
    {
        let mut guard = tx.lock().await;
        NodeDb::write_audit_with_user_tx(
            &mut guard,
            claims.tenant_id,
            Some(claims.user_id),
            "merchant.provisioned",
            audit_details.clone(),
        )
        .await
        .map_err(db_conflict_or_500)?;
        NodeDb::write_audit_with_user_tx(
            &mut guard,
            tenant.id,
            Some(owner_id),
            "merchant.provisioned",
            audit_details,
        )
        .await
        .map_err(db_conflict_or_500)?;
    }

    Ok(ProvisionOutcome {
        tenant,
        owner_id,
        project,
        wallet_entry,
        wallet_skipped_reason,
    })
}
