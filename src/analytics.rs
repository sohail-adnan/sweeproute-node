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
use time::OffsetDateTime;
use uuid::Uuid;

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
    /// N-UI1 totals range (`7d`, `30d`, `90d`, `all`); read only
    /// by the totals route, which shares this one query shape
    /// with the funnel route instead of defining a second
    /// near-identical query struct.
    #[serde(default)]
    pub range: Option<String>,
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
) -> Result<Vec<MerchantFunnel>, String> {
    let rows = db
        .query_funnel_rows(
            tenant_id,
            project_id,
            chain_id,
            token_address,
            period_start,
            period_end,
        )
        .await
        .map_err(|e| e.to_string())?;

    let mut funnels = Vec::with_capacity(rows.len());
    for row in rows {
        let (created_to_paid_rate, paid_to_swept_rate, overall_conversion_rate) =
            rates(row.total_created, row.total_paid, row.total_swept);
        funnels.push(MerchantFunnel {
            project_id: row.project_id,
            project_name: row.project_name,
            chain_id: row.chain_id,
            token_address: row.token_address,
            token_symbol: row.token_symbol,
            funnel: ConversionFunnel {
                total_created: row.total_created,
                total_paid: row.total_paid,
                total_swept: row.total_swept,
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

/// Load the tenant's raw payment rows and compute the ranged
/// totals through the central analytics engine
/// (`src/analytics_engine.rs`). Tenant scoping is the session
/// tenant only; a `project_id` from another tenant matches no
/// rows, so it can only ever narrow the caller's own numbers.
/// One totals request: the caller's tenant, the optional project
/// narrowing, and the parsed range, bundled so the route hands
/// the computation a single value.
pub struct TotalsRequest {
    pub tenant_id: Uuid,
    pub project_id: Option<Uuid>,
    pub days: Option<i64>,
    pub now: OffsetDateTime,
}

pub async fn query_totals(
    db: &NodeDb,
    request: TotalsRequest,
) -> Result<Vec<crate::analytics_engine::AnalyticsTotals>, String> {
    let rows = db
        .list_analytics_payment_rows(request.tenant_id, request.project_id)
        .await
        .map_err(|e| e.to_string())?;
    let start = request
        .days
        .map(|d| request.now.unix_timestamp() - d * 86_400);
    crate::analytics_engine::totals(&rows, start, request.project_id.is_some())
}

/// Parse the `range` view control: `7d`, `30d`, `90d` or `all`.
/// Anything else is refused, never silently widened.
pub fn parse_range(raw: Option<&str>) -> Result<Option<i64>, String> {
    match raw.unwrap_or("30d") {
        "7d" => Ok(Some(7)),
        "30d" => Ok(Some(30)),
        "90d" => Ok(Some(90)),
        "all" => Ok(None),
        other => Err(format!("unknown analytics range: {other}")),
    }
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

    #[test]
    fn analytics_module_contains_no_sqlx_or_pool_bypass() {
        let src = include_str!("analytics.rs");
        let prod_src = src.split("#[cfg(test)]").next().unwrap_or(src);
        assert!(
            !prod_src.contains("sqlx"),
            "src/analytics.rs must not reference sqlx directly; move queries to src/db/"
        );
        assert!(
            !prod_src.contains(".pool("),
            "src/analytics.rs must not call db.pool(); use NodeDb methods"
        );
    }
}
