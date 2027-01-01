use std::{collections::HashMap, sync::Arc};

use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::super::{err, require_auth, NodeState};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchQuery {
    q: String,
    scope: Option<String>,
    limit: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResponse {
    results: Vec<SearchResult>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResult {
    doc_id: String,
    merchant_domain: String,
    kind: String,
    title: String,
    body: String,
    score: f32,
}

pub(super) fn mount_search_routes(
    router: Router<Arc<NodeState>>,
    modules: sweeproute_modules::ModuleSet,
) -> Router<Arc<NodeState>> {
    if modules.is_enabled(sweeproute_modules::Module::Search) {
        router.route("/api/search", get(search))
    } else {
        router
    }
}

async fn search(
    State(state): State<Arc<NodeState>>,
    Query(query): Query<SearchQuery>,
    headers: HeaderMap,
) -> Result<Json<SearchResponse>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let limit = query.limit.unwrap_or(20);
    let query_text = valid_query(&query.q, limit).map_err(search_bad_request)?;
    let limit = limit.min(100);
    let scope = query
        .scope
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|_| search_bad_request("scope must be a project UUID"))?;
    let role = claims
        .role
        .parse::<crate::rbac::Role>()
        .map_err(|_| err(StatusCode::FORBIDDEN, "insufficient role"))?;
    let tenant_scoped = role.is_tenant_scoped();
    let tenant_can_read_projects = tenant_scoped
        && authorize_tenant_read(&state, &claims, crate::rbac::Resource::Project).await;
    let invoice_module_enabled = cfg!(feature = "invoice")
        && state
            .modules
            .is_enabled(sweeproute_modules::Module::Invoice);
    let tenant_can_read_invoices = tenant_scoped
        && invoice_module_enabled
        && authorize_tenant_read(&state, &claims, crate::rbac::Resource::Invoice).await;
    // Fiat rails have no runtime module toggle: this block exists
    // only when the `fiat` compile feature is in the binary.
    #[cfg(feature = "fiat")]
    let tenant_can_read_fiat = tenant_scoped
        && crate::rbac::authorize_tenant(
            &state.db,
            &claims,
            crate::rbac::Resource::Fiat,
            crate::rbac::Action::Read,
        )
        .await;
    #[cfg(not(feature = "fiat"))]
    let tenant_can_read_fiat = false;
    let can_read_audit = scope.is_none()
        && tenant_scoped
        && crate::rbac::authorize_tenant(
            &state.db,
            &claims,
            crate::rbac::Resource::Policy,
            crate::rbac::Action::Read,
        )
        .await;
    let can_read_any_project_data = !tenant_scoped
        || tenant_can_read_projects
        || tenant_can_read_invoices
        || tenant_can_read_fiat;
    let projects = if can_read_any_project_data {
        state
            .db
            .list_projects_for_scope(
                claims.tenant_id,
                tenant_scoped
                    && (tenant_can_read_projects
                        || tenant_can_read_invoices
                        || tenant_can_read_fiat),
            )
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    } else {
        Vec::new()
    };
    if let Some(scope_id) = scope
        && !projects.iter().any(|project| project.id == scope_id)
    {
        return Err(err(StatusCode::NOT_FOUND, "project not found"));
    }

    let mut project_domains = HashMap::new();
    let mut docs = Vec::new();
    for project in projects
        .iter()
        .filter(|project| scope.is_none_or(|scope_id| project.id == scope_id))
    {
        let can_read_project = if tenant_scoped {
            tenant_can_read_projects
        } else {
            crate::rbac::authorize_project(
                &state.db,
                &claims,
                crate::rbac::Resource::Project,
                crate::rbac::Action::Read,
                project.id,
            )
            .await
        };
        let can_read_invoice = authorize_project_read(
            &state,
            &claims,
            project.id,
            crate::rbac::Resource::Invoice,
            tenant_scoped,
            tenant_can_read_invoices,
            invoice_module_enabled,
        )
        .await;
        #[cfg(feature = "fiat")]
        let can_read_fiat = authorize_project_read(
            &state,
            &claims,
            project.id,
            crate::rbac::Resource::Fiat,
            tenant_scoped,
            tenant_can_read_fiat,
            // The fiat module is enabled by construction here:
            // this block compiles only with the `fiat` feature.
            true,
        )
        .await;
        #[cfg(not(feature = "fiat"))]
        let can_read_fiat = false;
        if !can_read_project && !can_read_invoice && !can_read_fiat {
            continue;
        }
        let domain = project_search_domain(claims.tenant_id, project.id, tenant_scoped);
        project_domains.insert(
            project.id,
            (
                domain.clone(),
                can_read_project,
                can_read_invoice,
                can_read_fiat,
            ),
        );
        if can_read_project {
            docs.push(crate::search::SearchDocument {
                doc_id: project.id.to_string(),
                merchant_domain: domain.clone(),
                kind: "project".to_string(),
                title: project.name.clone(),
                body: format!("{} {}", project.recipient_address, project.fee_payer_mode),
            });
        }
    }

    if project_domains.is_empty()
        && !can_read_audit
        && !(tenant_can_read_projects || tenant_can_read_invoices || tenant_can_read_fiat)
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }

    if project_domains
        .values()
        .any(|(_, _, can_read_invoice, _)| *can_read_invoice)
    {
        let payments = state
            .db
            .list_payments_for_scope(claims.tenant_id, tenant_scoped, 200)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        for payment in &payments {
            push_project_document(
                &mut docs,
                &project_domains,
                payment.project_id,
                true,
                false,
                payment.id.to_string(),
                "payment",
                payment.order_id.clone(),
                format!(
                    "{} {} {} {}",
                    payment.status, payment.token_symbol, payment.chain_id, payment.deposit_address
                ),
            );
        }
    }

    #[cfg(feature = "webhook")]
    {
        if state
            .modules
            .is_enabled(sweeproute_modules::Module::Webhook)
        {
            let deliveries = state
                .db
                .list_webhook_deliveries(claims.tenant_id, 200)
                .await
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            for delivery in &deliveries {
                push_project_document(
                    &mut docs,
                    &project_domains,
                    delivery.project_id,
                    false,
                    false,
                    delivery.id.to_string(),
                    "delivery",
                    delivery.event_type.clone(),
                    format!(
                        "{} {} {}",
                        delivery.status,
                        delivery.attempts,
                        delivery.last_http_status.unwrap_or_default()
                    ),
                );
            }
        }
    }

    // Assigned only in the fiat-feature block below; without that
    // feature the flag simply stays false.
    #[cfg_attr(not(feature = "fiat"), allow(unused_mut))]
    let mut has_operator_fiat_documents = false;
    #[cfg(feature = "fiat")]
    if tenant_can_read_fiat {
        let invoices = if tenant_scoped {
            if state
                .db
                .is_node_scope_tenant(claims.tenant_id)
                .await
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            {
                state
                    .db
                    .list_fiat_invoices_in_node(claims.tenant_id, 200)
                    .await
            } else {
                state.db.list_fiat_invoices(claims.tenant_id, 200).await
            }
        } else {
            state.db.list_fiat_invoices(claims.tenant_id, 200).await
        }
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        for invoice in invoices {
            if let Some(project_id) = invoice.project_id {
                push_project_document(
                    &mut docs,
                    &project_domains,
                    project_id,
                    false,
                    true,
                    invoice.id.to_string(),
                    "payment",
                    invoice.external_ref,
                    format!("{} {}", invoice.status, invoice.currency),
                );
            } else if scope.is_none() && tenant_scoped {
                docs.push(crate::search::SearchDocument {
                    doc_id: invoice.id.to_string(),
                    merchant_domain: crate::rbac::tenant_domain(claims.tenant_id),
                    kind: "payment".to_string(),
                    title: invoice.external_ref,
                    body: format!("{} {}", invoice.status, invoice.currency),
                });
                has_operator_fiat_documents = true;
            }
        }
    }

    if can_read_audit {
        let domain = crate::rbac::tenant_domain(claims.tenant_id);
        let events = state
            .db
            .list_rbac_audit_logs(claims.tenant_id, 100)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        for event in events {
            docs.push(crate::search::SearchDocument {
                doc_id: event.id.to_string(),
                merchant_domain: domain.clone(),
                kind: "audit".to_string(),
                title: event.action,
                body: format!(
                    "{} {}",
                    event.user_id.map_or_else(String::new, |id| id.to_string()),
                    event.details
                ),
            });
        }
    }

    let index = crate::search::MerchantSearch::build(&docs)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut hits = Vec::new();
    let mut domains: Vec<String> = project_domains
        .values()
        .map(|(domain, _, _, _)| domain.clone())
        .collect();
    if can_read_audit || has_operator_fiat_documents {
        domains.push(crate::rbac::tenant_domain(claims.tenant_id));
    }
    domains.sort();
    domains.dedup();
    for domain in domains {
        let results = index
            .search(&domain, query_text, limit)
            .map_err(|e| search_bad_request(&e.to_string()))?;
        hits.extend(results);
    }
    hits.sort_by(|left, right| right.score.total_cmp(&left.score));
    hits.truncate(limit);
    Ok(Json(SearchResponse {
        results: hits
            .into_iter()
            .map(|hit| SearchResult {
                doc_id: hit.doc_id,
                merchant_domain: hit.merchant_domain,
                kind: hit.kind,
                title: hit.title,
                body: hit.body,
                score: hit.score,
            })
            .collect(),
    }))
}

fn valid_query(query: &str, limit: usize) -> Result<&str, &'static str> {
    if limit == 0 {
        return Err("limit must be positive");
    }
    let query = query.trim();
    if query.is_empty() || query.len() > 256 {
        Err("q must contain 1 to 256 characters")
    } else {
        Ok(query)
    }
}

fn search_bad_request(message: &str) -> (StatusCode, Json<Value>) {
    err(StatusCode::BAD_REQUEST, message)
}

async fn authorize_tenant_read(
    state: &NodeState,
    claims: &crate::auth::SessionClaims,
    resource: crate::rbac::Resource,
) -> bool {
    crate::rbac::authorize_tenant(&state.db, claims, resource, crate::rbac::Action::Read).await
}

async fn authorize_project_read(
    state: &NodeState,
    claims: &crate::auth::SessionClaims,
    project_id: Uuid,
    resource: crate::rbac::Resource,
    tenant_scoped: bool,
    tenant_granted: bool,
    module_enabled: bool,
) -> bool {
    if !module_enabled {
        false
    } else if tenant_scoped {
        tenant_granted
    } else {
        crate::rbac::authorize_project(
            &state.db,
            claims,
            resource,
            crate::rbac::Action::Read,
            project_id,
        )
        .await
    }
}

fn project_scoped_document(
    project_domains: &HashMap<Uuid, (String, bool, bool, bool)>,
    project_id: Uuid,
    invoice_resource: bool,
    fiat_resource: bool,
    doc_id: String,
    kind: &str,
    title: String,
    body: String,
) -> Option<crate::search::SearchDocument> {
    let (domain, can_read_project, can_read_invoice, can_read_fiat) =
        project_domains.get(&project_id)?;
    let authorized = if fiat_resource {
        can_read_fiat
    } else if invoice_resource {
        can_read_invoice
    } else {
        can_read_project
    };
    authorized.then(|| crate::search::SearchDocument {
        doc_id,
        merchant_domain: domain.clone(),
        kind: kind.to_string(),
        title,
        body,
    })
}

fn push_project_document(
    docs: &mut Vec<crate::search::SearchDocument>,
    project_domains: &HashMap<Uuid, (String, bool, bool, bool)>,
    project_id: Uuid,
    invoice_resource: bool,
    fiat_resource: bool,
    doc_id: String,
    kind: &str,
    title: String,
    body: String,
) {
    if let Some(document) = project_scoped_document(
        project_domains,
        project_id,
        invoice_resource,
        fiat_resource,
        doc_id,
        kind,
        title,
        body,
    ) {
        docs.push(document);
    }
}

fn project_search_domain(tenant_id: Uuid, project_id: Uuid, tenant_scoped: bool) -> String {
    if tenant_scoped {
        crate::rbac::tenant_domain(tenant_id)
    } else {
        crate::rbac::project_domain(tenant_id, project_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{MerchantSearch, SearchDocument};

    #[test]
    fn project_search_domains_are_derived_from_the_authenticated_tenant() {
        let tenant_a = Uuid::from_u128(1);
        let tenant_b = Uuid::from_u128(2);
        let project_a = Uuid::from_u128(10);
        let project_b = Uuid::from_u128(20);
        let domain_a = project_search_domain(tenant_a, project_a, false);
        let domain_b = project_search_domain(tenant_b, project_b, false);
        let index = MerchantSearch::build(&[
            SearchDocument {
                doc_id: project_a.to_string(),
                merchant_domain: domain_a.clone(),
                kind: "project".to_string(),
                title: "Invoice merchant".to_string(),
                body: "Project A".to_string(),
            },
            SearchDocument {
                doc_id: project_b.to_string(),
                merchant_domain: domain_b,
                kind: "project".to_string(),
                title: "Invoice merchant".to_string(),
                body: "Project B".to_string(),
            },
        ])
        .expect("build search index");

        let hits = index
            .search(&domain_a, "invoice", 10)
            .expect("search authenticated project scope");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].doc_id, project_a.to_string());
        assert_eq!(hits[0].merchant_domain, domain_a);
    }

    #[test]
    fn tenant_search_domain_is_derived_from_claims_not_the_requested_scope() {
        let tenant = Uuid::from_u128(1);
        let requested_project = Uuid::from_u128(42);
        assert_eq!(
            project_search_domain(tenant, requested_project, true),
            crate::rbac::tenant_domain(tenant)
        );
    }
}
