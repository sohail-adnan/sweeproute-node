//! Analytics funnel for the payment lifecycle: created -> paid ->
//! swept, per project/chain/token, for the caller's tenant only.
//!
//! Feature `analytics`, OFF by default. Definitions follow the real
//! schema (migrations 0001/0002): a payment is *paid* when its status
//! is `complete` (there is no `swept` status), and *swept* when
//! `sweep_batch_id` is set. Optional filters are appended to the SQL
//! only when present, so bind parameters always match placeholders.
//! No secret/PII in the response beyond the caller's own project
//! names; access is the caller's session tenant, nothing wider.

use serde::{Deserialize, Serialize};
use sqlx::{types::Uuid, Row};
use time::OffsetDateTime;

use crate::db::NodeDb;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunnelQuery {
    #[serde(default)]
    pub project_id: Option<Uuid>,
    #[serde(default)]
    pub chain_id: Option<i64>,
    #[serde(default)]
    pub token_address: Option<String>,
    #[serde(default)]
    pub days: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversionFunnel {
    pub total_created: i64,
    pub total_paid: i64,
    pub total_swept: i64,
    pub created_to_paid_rate: f64,
    pub paid_to_swept_rate: f64,
    pub overall_conversion_rate: f64,
    pub period_start: OffsetDateTime,
    pub period_end: OffsetDateTime,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchantFunnel {
    pub project_id: Uuid,
    pub project_name: String,
    pub chain_id: i64,
    pub token_address: String,
    pub token_symbol: String,
    pub funnel: ConversionFunnel,
}

/// Conversion rates with zero-division defined as 0.0.
fn rates(created: i64, paid: i64, swept: i64) -> (f64, f64, f64) {
    let pct = |num: i64, den: i64| {
        if den > 0 {
            num as f64 / den as f64
        } else {
            0.0
        }
    };
    (pct(paid, created), pct(swept, paid), pct(swept, created))
}

pub async fn query_funnel_data(
    db: &NodeDb,
    tenant_id: Uuid,
    project_id: Option<Uuid>,
    chain_id: Option<i64>,
    token_address: Option<&str>,
    period_start: OffsetDateTime,
    period_end: OffsetDateTime,
) -> Result<Vec<MerchantFunnel>, sqlx::Error> {
    // Filter clauses are appended only for present filters, and the
    // binds below follow exactly the same order.
    let mut sql = String::from(
        "SELECT p.id as project_id, p.name as project_name, pay.chain_id, \
         pay.token_address, pay.token_symbol, \
         COUNT(*) as total_created, \
         COUNT(*) FILTER (WHERE pay.status = 'complete') as total_paid, \
         COUNT(*) FILTER (WHERE pay.sweep_batch_id IS NOT NULL) as total_swept \
         FROM payments pay JOIN projects p ON pay.project_id = p.id \
         WHERE p.tenant_id = $1 AND pay.created_at >= $2 AND pay.created_at <= $3",
    );
    let mut next = 4;
    if project_id.is_some() {
        sql.push_str(&format!(" AND pay.project_id = ${next}"));
        next += 1;
    }
    if chain_id.is_some() {
        sql.push_str(&format!(" AND pay.chain_id = ${next}"));
        next += 1;
    }
    if token_address.is_some() {
        sql.push_str(&format!(" AND pay.token_address = ${next}"));
    }
    sql.push_str(
        " GROUP BY p.id, p.name, pay.chain_id, pay.token_address, pay.token_symbol \
         ORDER BY p.name, pay.chain_id, pay.token_symbol",
    );

    let mut query = sqlx::query(&sql)
        .bind(tenant_id)
        .bind(period_start)
        .bind(period_end);
    if let Some(pid) = project_id {
        query = query.bind(pid);
    }
    if let Some(cid) = chain_id {
        query = query.bind(cid);
    }
    if let Some(token) = token_address {
        query = query.bind(token);
    }
    let pool = db.pool();
    let rows = query.fetch_all(&pool).await?;

    let mut funnels = Vec::new();
    for row in rows {
        let total_created: i64 = row.get("total_created");
        let total_paid: i64 = row.get("total_paid");
        let total_swept: i64 = row.get("total_swept");
        let (created_to_paid_rate, paid_to_swept_rate, overall_conversion_rate) =
            rates(total_created, total_paid, total_swept);
        funnels.push(MerchantFunnel {
            project_id: row.get("project_id"),
            project_name: row.get("project_name"),
            chain_id: row.get("chain_id"),
            token_address: row.get("token_address"),
            token_symbol: row.get("token_symbol"),
            funnel: ConversionFunnel {
                total_created,
                total_paid,
                total_swept,
                created_to_paid_rate,
                paid_to_swept_rate,
                overall_conversion_rate,
                period_start,
                period_end,
            },
        });
    }
    Ok(funnels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_match_hand_computed_values() {
        let (to_paid, to_swept, overall) = rates(100, 80, 70);
        assert!((to_paid - 0.8).abs() < f64::EPSILON);
        assert!((to_swept - 0.875).abs() < f64::EPSILON);
        assert!((overall - 0.7).abs() < f64::EPSILON);
    }

    #[test]
    fn rates_zero_denominators_are_zero_not_nan() {
        assert_eq!(rates(0, 0, 0), (0.0, 0.0, 0.0));
        assert_eq!(rates(10, 0, 0), (0.0, 0.0, 0.0));
    }
}
