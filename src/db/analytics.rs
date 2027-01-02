//! Analytics funnel queries for the payment lifecycle
//! (created -> paid -> swept), scoped to the caller's tenant.

use std::fmt::Write as _;

use super::records::row_get;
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

/// One row of the SQL test oracle (see
/// `NodeDb::analytics_oracle_totals`): the totals shape the
/// reconciliation test compares the engine against, field for
/// field. Test-only.
#[cfg(test)]
#[derive(Debug, sqlx::FromRow)]
pub struct AnalyticsOracleRow {
    pub token_symbol: String,
    pub token_decimals: i16,
    pub volume: String,
    pub n: i64,
    pub paid: i64,
    pub expired: i64,
    pub op_fee: String,
    pub plat_fee: String,
}

impl NodeDb {
    /// Raw payment rows for the N-UI1 analytics totals, scoped to
    /// the caller's tenant (and optionally to one of its projects).
    ///
    /// This loader performs NO aggregation: the production totals
    /// are computed by the Polars engine in
    /// `src/analytics_engine.rs`. Amount and fee columns are the
    /// node's recorded integer minor units (TEXT in the schema);
    /// a value that does not parse as an integer fails the whole
    /// read closed instead of being silently dropped or floated.
    pub async fn list_analytics_payment_rows(
        &self,
        tenant_id: Uuid,
        project_id: Option<Uuid>,
    ) -> Result<Vec<crate::analytics_engine::PaymentAnalyticsRow>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT pay.project_id, pay.token_symbol, pay.token_decimals, pay.status, \
             pay.expected_amount, pay.operator_fee, pay.platform_fee, pay.created_at \
             FROM payments pay JOIN projects p ON pay.project_id = p.id \
             WHERE p.tenant_id = $1 AND ($2::uuid IS NULL OR pay.project_id = $2) \
             ORDER BY pay.created_at, pay.id",
        )
        .bind(tenant_id)
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let parse = |col: &str| -> Result<i128, sqlx::Error> {
                let raw: String = row.get(col);
                raw.trim().parse::<i128>().map_err(|_| {
                    sqlx::Error::Decode(Box::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "analytics: payment column {col} is not an integer minor-unit value"
                        ),
                    )))
                })
            };
            let created_at: OffsetDateTime = row.get("created_at");
            out.push(crate::analytics_engine::PaymentAnalyticsRow {
                created_at_unix: created_at.unix_timestamp(),
                status: row.get("status"),
                expected_minor: parse("expected_amount")?,
                operator_fee_minor: parse("operator_fee")?,
                platform_fee_minor: parse("platform_fee")?,
                token_symbol: row.get("token_symbol"),
                token_decimals: i32::from(row.get::<i16, _>("token_decimals")),
                project_id: row.get("project_id"),
            });
        }
        Ok(out)
    }

    /// Test-only fixture writer for the N-UI1 reconciliation test:
    /// inserts one deposit address and one payment with explicit
    /// status, amounts, fees and `created_at`, which the public
    /// invoice path cannot set directly.
    #[cfg(test)]
    pub async fn insert_analytics_fixture_payment(
        &self,
        project_id: Uuid,
        status: &str,
        expected_amount: &str,
        operator_fee: &str,
        platform_fee: &str,
        created_at: OffsetDateTime,
    ) -> Result<(), sqlx::Error> {
        // One statement: the deposit row is inserted by the CTE
        // and the payment references it, so the fixture is atomic.
        sqlx::query(
            "WITH dep AS ( \
               INSERT INTO deposit_addresses (id, project_id, chain_id, order_id, order_id_bytes32, salt, recipient_address, operator_collector, deposit_address) \
               VALUES ($1, $2, 84532, $3, '0x00', '0x00', '0x0000000000000000000000000000000000000001', '0x0000000000000000000000000000000000000002', '0x0000000000000000000000000000000000000003') \
               RETURNING id \
             ) \
             INSERT INTO payments (id, project_id, deposit_address_id, chain_id, token_address, token_symbol, token_decimals, base_amount, expected_amount, platform_fee, operator_fee, net_amount, fee_payer_mode, status, expires_at, created_at, updated_at) \
             SELECT $4, $2, dep.id, 84532, '0x00000000000000000000000000000000000000aa', 'USDC', 6, $5, $5, $6, $7, $5, 'merchant_absorbs', $8, $9 + interval '1 day', $9, $9 FROM dep",
        )
        .bind(Uuid::new_v4())
        .bind(project_id)
        .bind(format!("analytics-fixture-{}", Uuid::new_v4().simple()))
        .bind(Uuid::new_v4())
        .bind(expected_amount)
        .bind(platform_fee)
        .bind(operator_fee)
        .bind(status)
        .bind(created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// TEST ORACLE ONLY (N-UI1 reconciliation test): the SQL
    /// aggregation of the same totals the Polars engine computes
    /// in production. This is deliberately NOT called by any
    /// production path — the engine is the only production
    /// aggregation — it exists so the reconciliation test can
    /// prove engine output equals SQL-computed expectations to
    /// the unit on the same records. Sums go through Postgres
    /// `numeric`, never floats.
    #[cfg(test)]
    pub async fn analytics_oracle_totals(
        &self,
        tenant_id: Uuid,
        project_id: Option<Uuid>,
        range_start: Option<OffsetDateTime>,
    ) -> Result<Vec<AnalyticsOracleRow>, sqlx::Error> {
        sqlx::query_as(
            "SELECT pay.token_symbol, pay.token_decimals, \
             COALESCE(SUM(pay.expected_amount::numeric) FILTER (WHERE pay.status = 'complete'), 0)::text AS volume, \
             COUNT(*) AS n, \
             COUNT(*) FILTER (WHERE pay.status = 'complete') AS paid, \
             COUNT(*) FILTER (WHERE pay.status = 'expired') AS expired, \
             COALESCE(SUM(pay.operator_fee::numeric) FILTER (WHERE pay.status = 'complete'), 0)::text AS op_fee, \
             COALESCE(SUM(pay.platform_fee::numeric) FILTER (WHERE pay.status = 'complete'), 0)::text AS plat_fee \
             FROM payments pay JOIN projects p ON pay.project_id = p.id \
             WHERE p.tenant_id = $1 AND ($2::uuid IS NULL OR pay.project_id = $2) \
             AND ($3::timestamptz IS NULL OR pay.created_at >= $3) \
             GROUP BY pay.token_symbol, pay.token_decimals \
             ORDER BY pay.token_symbol, pay.token_decimals",
        )
        .bind(tenant_id)
        .bind(project_id)
        .bind(range_start)
        .fetch_all(&self.pool)
        .await
    }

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
            let _ = write!(sql, " AND pay.project_id = ${next}");
            next += 1;
        }
        if chain_id.is_some() {
            let _ = write!(sql, " AND pay.chain_id = ${next}");
            next += 1;
        }
        if token_address.is_some() {
            write!(sql, " AND pay.token_address = ${next}")
                .expect("writing to a String cannot fail");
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
            .map(|row| {
                row_get!(row => FunnelRow {
                    project_id,
                    project_name,
                    chain_id,
                    token_address,
                    token_symbol,
                    total_created,
                    total_paid,
                    total_swept,
                })
            })
            .collect())
    }
}
