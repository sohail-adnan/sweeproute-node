//! Database layer for issuer blacklist monitoring (feature
//! `blacklist-monitor`, migration 0027, CONTRACTS C33).
//!
//! Two stores: the durable per-target blacklist state (so
//! transition-only alerting survives restarts and the status
//! view has something to read) and the per-party new-invoice
//! pause set (so invoice creation consults one small table
//! instead of recomputing chain state). This file only moves
//! rows; every chain read stays in `crate::blacklist_monitor`
//! through `crate::rpc`, and every decision rule is a pure
//! function there.

use super::records::{
    execute_affected, execute_ok, fetch_all_mapped, fetch_optional_mapped, row_get,
};
use super::{NodeDb, OffsetDateTime, Row, Uuid};

/// One address the monitor cares about, with its party
/// attribution. Built by the monitor from configuration
/// (factory, platform collector) and from the party target
/// queries below (operator collector, merchant recipient,
/// open deposit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlacklistTargetRecord {
    /// Lowercase `0x` address.
    pub address: String,
    /// factory / platform_collector / operator_collector /
    /// merchant_recipient / deposit.
    pub target_kind: String,
    pub tenant_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
}

/// The last known issuer-blacklist state of one target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlacklistStateRecord {
    pub chain_id: i64,
    pub token_address: String,
    pub address: String,
    pub target_kind: String,
    pub tenant_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub blacklisted: bool,
    pub first_detected_block: Option<i64>,
    pub first_detected_tx: Option<String>,
    pub last_checked_block: i64,
    pub updated_at: OffsetDateTime,
}

/// One active new-invoice pause. `source` is `monitor` (set by
/// the monitor itself under the auto-pause switch; clears
/// automatically when the address leaves the blacklist) or
/// `operator` (the operator's one-step action on the alert;
/// lifted only by the operator).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlacklistPauseRecord {
    pub chain_id: i64,
    /// platform / tenant / project.
    pub scope_kind: String,
    /// The zero UUID for the platform scope.
    pub scope_id: Uuid,
    pub source: String,
    pub reason: String,
    pub created_at: OffsetDateTime,
}

const STATE_COLUMNS: &str = "chain_id, token_address, address, target_kind, tenant_id, \
     project_id, blacklisted, first_detected_block, first_detected_tx, \
     last_checked_block, updated_at";

const PAUSE_COLUMNS: &str = "chain_id, scope_kind, scope_id, source, reason, created_at";

fn state_from_row(row: &sqlx::postgres::PgRow) -> BlacklistStateRecord {
    row_get!(row => BlacklistStateRecord {
        chain_id,
        token_address,
        address,
        target_kind,
        tenant_id,
        project_id,
        blacklisted,
        first_detected_block,
        first_detected_tx,
        last_checked_block,
        updated_at,
    })
}

fn operator_target(row: &sqlx::postgres::PgRow) -> BlacklistTargetRecord {
    BlacklistTargetRecord {
        address: row.get("address"),
        target_kind: "operator_collector".to_string(),
        tenant_id: Some(row.get("id")),
        project_id: None,
    }
}

fn merchant_target(row: &sqlx::postgres::PgRow) -> BlacklistTargetRecord {
    BlacklistTargetRecord {
        address: row.get("address"),
        target_kind: "merchant_recipient".to_string(),
        tenant_id: Some(row.get("tenant_id")),
        project_id: Some(row.get("id")),
    }
}

fn deposit_target(row: &sqlx::postgres::PgRow) -> BlacklistTargetRecord {
    BlacklistTargetRecord {
        address: row.get("address"),
        target_kind: "deposit".to_string(),
        tenant_id: Some(row.get("tenant_id")),
        project_id: Some(row.get("project_id")),
    }
}

fn pause_from_row(row: &sqlx::postgres::PgRow) -> BlacklistPauseRecord {
    row_get!(row => BlacklistPauseRecord {
        chain_id,
        scope_kind,
        scope_id,
        source,
        reason,
        created_at,
    })
}

impl NodeDb {
    /// Every tenant's operator collector wallet: the operator
    /// party target, one per tenant.
    pub async fn list_blacklist_operator_targets(
        &self,
    ) -> Result<Vec<BlacklistTargetRecord>, sqlx::Error> {
        fetch_all_mapped(
            &self.pool,
            sqlx::query(
                "SELECT id, lower(operator_collector) AS address FROM tenants \
             WHERE operator_collector <> ''",
            ),
            operator_target,
        )
        .await
    }

    /// Every project's merchant recipient wallet: the merchant
    /// party target, one per project.
    pub async fn list_blacklist_merchant_targets(
        &self,
    ) -> Result<Vec<BlacklistTargetRecord>, sqlx::Error> {
        fetch_all_mapped(
            &self.pool,
            sqlx::query(
                "SELECT id, tenant_id, lower(recipient_address) AS address FROM projects \
             WHERE recipient_address <> ''",
            ),
            merchant_target,
        )
        .await
    }

    /// Deposit addresses of invoices still open on one chain
    /// (pending, scanning or confirming): the deposit targets.
    /// A swept or expired invoice's address is one-time and
    /// empty by design, so it leaves the target set.
    pub async fn list_blacklist_deposit_targets(
        &self,
        chain_id: i64,
    ) -> Result<Vec<BlacklistTargetRecord>, sqlx::Error> {
        fetch_all_mapped(
            &self.pool,
            sqlx::query(
                "SELECT DISTINCT lower(d.deposit_address) AS address, p.project_id, pr.tenant_id \
             FROM deposit_addresses d \
             JOIN payments p ON p.deposit_address_id = d.id \
             JOIN projects pr ON pr.id = p.project_id \
             WHERE d.chain_id = $1 AND p.status IN ('pending', 'scanning', 'confirming')",
            )
            .bind(chain_id),
            deposit_target,
        )
        .await
    }

    /// The stored state of one target, if it was ever checked.
    pub async fn get_blacklist_state(
        &self,
        chain_id: i64,
        token_address: &str,
        address: &str,
    ) -> Result<Option<BlacklistStateRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT {STATE_COLUMNS} FROM blacklist_states \
             WHERE chain_id = $1 AND token_address = $2 AND address = $3"
        );
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(&sql)
                .bind(chain_id)
                .bind(token_address)
                .bind(address),
            state_from_row,
        )
        .await
    }

    /// Every stored state row visible to one operator tenant:
    /// the platform rows (no tenant) plus the tenant's own.
    /// The status view reads this.
    pub async fn list_blacklist_states(
        &self,
        tenant_id: Uuid,
    ) -> Result<Vec<BlacklistStateRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT {STATE_COLUMNS} FROM blacklist_states \
             WHERE tenant_id IS NULL OR tenant_id = $1 \
             ORDER BY chain_id, address"
        );
        fetch_all_mapped(
            &self.pool,
            sqlx::query(&sql).bind(tenant_id),
            state_from_row,
        )
        .await
    }

    /// Records the latest known state of one target. The first
    /// detection evidence (block and transaction) is kept from
    /// the transition that raised it and is never overwritten
    /// by a later re-check; a clearing check clears it.
    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_blacklist_state(
        &self,
        chain_id: i64,
        token_address: &str,
        target: &BlacklistTargetRecord,
        blacklisted: bool,
        detected_block: Option<i64>,
        detected_tx: Option<&str>,
        checked_block: i64,
    ) -> Result<(), sqlx::Error> {
        execute_ok(
            &self.pool,
            sqlx::query(
                "INSERT INTO blacklist_states (chain_id, token_address, address, target_kind, \
                 tenant_id, project_id, blacklisted, first_detected_block, \
                 first_detected_tx, last_checked_block, updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10, now()) \
             ON CONFLICT (chain_id, token_address, address) DO UPDATE SET \
                 target_kind = EXCLUDED.target_kind, \
                 tenant_id = EXCLUDED.tenant_id, \
                 project_id = EXCLUDED.project_id, \
                 blacklisted = EXCLUDED.blacklisted, \
                 first_detected_block = CASE WHEN EXCLUDED.blacklisted \
                     THEN COALESCE(blacklist_states.first_detected_block, EXCLUDED.first_detected_block) \
                     ELSE NULL END, \
                 first_detected_tx = CASE WHEN EXCLUDED.blacklisted \
                     THEN COALESCE(blacklist_states.first_detected_tx, EXCLUDED.first_detected_tx) \
                     ELSE NULL END, \
                 last_checked_block = EXCLUDED.last_checked_block, \
                 updated_at = now()",
            )
            .bind(chain_id)
            .bind(token_address)
            .bind(&target.address)
            .bind(&target.target_kind)
            .bind(target.tenant_id)
            .bind(target.project_id)
            .bind(blacklisted)
            .bind(detected_block)
            .bind(detected_tx)
            .bind(checked_block),
        )
        .await
    }

    /// Sets (or refreshes) one party's new-invoice pause.
    pub async fn set_blacklist_pause(
        &self,
        chain_id: i64,
        scope_kind: &str,
        scope_id: Uuid,
        source: &str,
        reason: &str,
    ) -> Result<(), sqlx::Error> {
        execute_ok(
            &self.pool,
            sqlx::query(
                "INSERT INTO blacklist_pauses (chain_id, scope_kind, scope_id, source, reason) \
             VALUES ($1,$2,$3,$4,$5) \
             ON CONFLICT (chain_id, scope_kind, scope_id) DO UPDATE SET \
                 source = EXCLUDED.source, reason = EXCLUDED.reason",
            )
            .bind(chain_id)
            .bind(scope_kind)
            .bind(scope_id)
            .bind(source)
            .bind(reason),
        )
        .await
    }

    /// Shared tail of the two pause lifts: run one of the two
    /// fixed DELETE statements (the source-pinned one binds the
    /// source as `$4`, the other binds nothing extra) and report
    /// whether a pause was actually lifted.
    async fn delete_blacklist_pause(
        &self,
        sql: &'static str,
        chain_id: i64,
        scope_kind: &str,
        scope_id: Uuid,
        source: Option<&str>,
    ) -> Result<bool, sqlx::Error> {
        let query = sqlx::query(sql)
            .bind(chain_id)
            .bind(scope_kind)
            .bind(scope_id);
        let query = match source {
            Some(source) => query.bind(source),
            None => query,
        };
        execute_affected(&self.pool, query).await
    }

    /// Lifts one party's pause, but only a pause set by the
    /// same source: the monitor's automatic clearing must never
    /// lift an operator's deliberate pause, and the operator's
    /// resume names its own source too.
    pub async fn clear_blacklist_pause(
        &self,
        chain_id: i64,
        scope_kind: &str,
        scope_id: Uuid,
        source: &str,
    ) -> Result<bool, sqlx::Error> {
        self.delete_blacklist_pause(
            "DELETE FROM blacklist_pauses \
             WHERE chain_id = $1 AND scope_kind = $2 AND scope_id = $3 AND source = $4",
            chain_id,
            scope_kind,
            scope_id,
            Some(source),
        )
        .await
    }

    /// Lifts one party's pause whoever set it. The operator
    /// resume route uses this: the operator is the authority
    /// over both pause sources (his own action and the
    /// monitor's, which acts on his switch).
    pub async fn clear_blacklist_pause_any_source(
        &self,
        chain_id: i64,
        scope_kind: &str,
        scope_id: Uuid,
    ) -> Result<bool, sqlx::Error> {
        self.delete_blacklist_pause(
            "DELETE FROM blacklist_pauses \
             WHERE chain_id = $1 AND scope_kind = $2 AND scope_id = $3",
            chain_id,
            scope_kind,
            scope_id,
            None,
        )
        .await
    }

    /// The tenant that owns one project, if the project
    /// exists. The pause routes check a project scope against
    /// the caller's tenant with this.
    pub async fn blacklist_project_tenant(
        &self,
        project_id: Uuid,
    ) -> Result<Option<Uuid>, sqlx::Error> {
        fetch_optional_mapped(
            &self.pool,
            sqlx::query("SELECT tenant_id FROM projects WHERE id = $1").bind(project_id),
            |r| r.get("tenant_id"),
        )
        .await
    }

    /// Every active pause visible to one operator tenant: the
    /// platform pauses plus the tenant's own scopes.
    pub async fn list_blacklist_pauses(
        &self,
        tenant_id: Uuid,
    ) -> Result<Vec<BlacklistPauseRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT {PAUSE_COLUMNS} FROM blacklist_pauses \
             WHERE scope_kind = 'platform' OR scope_id = $1 \
                OR scope_id IN (SELECT id FROM projects WHERE tenant_id = $1) \
             ORDER BY chain_id, scope_kind, scope_id"
        );
        fetch_all_mapped(
            &self.pool,
            sqlx::query(&sql).bind(tenant_id),
            pause_from_row,
        )
        .await
    }

    /// The pause that blocks one new invoice, if any: a
    /// platform pause on the chain blocks every party, a
    /// tenant pause blocks the tenant's projects, a project
    /// pause blocks that project. Consulted by invoice
    /// creation only; existing deposits never read this.
    pub async fn blacklist_pause_for(
        &self,
        chain_id: i64,
        tenant_id: Uuid,
        project_id: Uuid,
    ) -> Result<Option<BlacklistPauseRecord>, sqlx::Error> {
        let sql = format!(
            "SELECT {PAUSE_COLUMNS} FROM blacklist_pauses \
             WHERE chain_id = $1 AND ((scope_kind = 'platform' AND scope_id = $2) \
                 OR (scope_kind = 'tenant' AND scope_id = $3) \
                 OR (scope_kind = 'project' AND scope_id = $4)) \
             ORDER BY scope_kind LIMIT 1"
        );
        fetch_optional_mapped(
            &self.pool,
            sqlx::query(&sql)
                .bind(chain_id)
                .bind(Uuid::nil())
                .bind(tenant_id)
                .bind(project_id),
            pause_from_row,
        )
        .await
    }
}
