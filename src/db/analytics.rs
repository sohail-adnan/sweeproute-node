//! Analytics funnel queries for the payment lifecycle
//! (created -> paid -> swept), scoped to the caller's tenant.

use super::{NodeDb, OffsetDateTime, Row, Uuid};

/// Raw aggregated row for a single (project, chain, token) funnel.
#[derive(Debug, Clone)]
pub struct FunnelRow {
    pub project_id: Uuid,
    pub project_name: String,
    pub chain_id: i64,
    pub token_address: String,
    pub token_symbol: String,
    pub total_created: i64,
    pub total_paid: i64,
    pub total_swept: i64,
}

impl NodeDb {
    pub async fn query_funnel_rows(
        &self,
        tenant_id: Uuid,
        project_id: Option<Uuid>,
        chain_id: Option<i64>,
        token_address: Option<&str>,
        period_start: OffsetDateTime,
        period_end: OffsetDateTime,
    ) -> Result<Vec<FunnelRow>, sqlx::Error> {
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
        let rows = query.fetch_all(&self.pool).await?;

        Ok(rows
            .into_iter()
            .map(|row| FunnelRow {
                project_id: row.get("project_id"),
                project_name: row.get("project_name"),
                chain_id: row.get("chain_id"),
                token_address: row.get("token_address"),
                token_symbol: row.get("token_symbol"),
                total_created: row.get("total_created"),
                total_paid: row.get("total_paid"),
                total_swept: row.get("total_swept"),
            })
            .collect())
    }
}
