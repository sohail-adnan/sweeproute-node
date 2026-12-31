//! Casbin `Adapter` implementation over `NodeDb`'s `casbin_rule` queries.
//!
//! `casbin-sqlx-adapter` 1.9.0 was evaluated and rejected due to dependency pin
//! conflicts (`casbin ^2.1.0` vs `=3.0.0`, `sqlx ^0.9` vs `0.8.6`). This
//! adapter implements Casbin 3.0.0's own `Adapter` trait directly over
//! `NodeDb`, supporting filtered domain loading and auto-save.

use async_trait::async_trait;
use casbin::error::AdapterError;
use casbin::{Adapter, Filter, Model, Result as CasbinResult};
use uuid::Uuid;

use crate::db::rbac::CasbinRuleRow;
use crate::db::{DbTx, NodeDb};

/// Casbin policy adapter backed by PostgreSQL `casbin_rule` via `NodeDb`.
#[derive(Clone)]
pub(crate) struct SqlxCasbinAdapter {
    db: NodeDb,
    tx: Option<DbTx>,
    is_filtered: bool,
}

impl SqlxCasbinAdapter {
    /// Creates a filtered adapter (so `Enforcer::new` does not load the entire
    /// `casbin_rule` table; callers load per-tenant domains via
    /// `load_filtered_policy`).
    pub(crate) fn new(db: NodeDb) -> Self {
        Self {
            db,
            tx: None,
            is_filtered: true,
        }
    }

    /// Creates a filtered adapter bound to an active provisioning transaction.
    pub(crate) fn new_tx(db: NodeDb, tx: DbTx) -> Self {
        Self {
            db,
            tx: Some(tx),
            is_filtered: true,
        }
    }

    /// Returns `true` when this tenant is initialized (`rbac_policy_state`
    /// when a row exists, falling back to `casbin_rule` existence otherwise).
    pub(crate) async fn has_tenant_policies(&self, tenant_id: Uuid) -> Result<bool, String> {
        self.db
            .casbin_has_tenant_policies(tenant_id)
            .await
            .map_err(|e| e.to_string())
    }

    /// Marks `tenant_id` as initialized in `rbac_policy_state`.
    pub(crate) async fn mark_tenant_initialized(&self, tenant_id: Uuid) -> Result<(), String> {
        if let Some(tx) = &self.tx {
            let mut guard = tx.lock().await;
            NodeDb::casbin_mark_tenant_initialized_tx(&mut guard, tenant_id)
                .await
                .map_err(|e| e.to_string())
        } else {
            self.db
                .casbin_mark_tenant_initialized(tenant_id)
                .await
                .map_err(|e| e.to_string())
        }
    }
}

fn adapter_err<E>(err: E) -> casbin::Error
where
    E: std::error::Error + Send + Sync + 'static,
{
    casbin::Error::AdapterError(AdapterError(Box::new(err)))
}

fn to_row(ptype: &str, rule: &[String]) -> CasbinRuleRow {
    let get = |idx: usize| rule.get(idx).cloned().unwrap_or_default();
    CasbinRuleRow {
        ptype: ptype.to_string(),
        v0: get(0),
        v1: get(1),
        v2: get(2),
        v3: get(3),
        v4: get(4),
        v5: get(5),
    }
}

fn load_rows_into_model(m: &mut dyn Model, rows: Vec<CasbinRuleRow>) {
    for row in rows {
        let Some(sec) = row.ptype.chars().next() else {
            continue;
        };
        let sec_str = sec.to_string();
        let vals: Vec<String> = [row.v0, row.v1, row.v2, row.v3, row.v4, row.v5]
            .into_iter()
            .take_while(|v| !v.is_empty())
            .collect();
        if !vals.is_empty() {
            m.add_policy(&sec_str, &row.ptype, vals);
        }
    }
}

#[async_trait]
impl Adapter for SqlxCasbinAdapter {
    async fn load_policy(&mut self, m: &mut dyn Model) -> CasbinResult<()> {
        let rows = self.db.casbin_load_all().await.map_err(adapter_err)?;
        load_rows_into_model(m, rows);
        Ok(())
    }

    async fn load_filtered_policy<'a>(
        &mut self,
        m: &mut dyn Model,
        f: Filter<'a>,
    ) -> CasbinResult<()> {
        let p_domains: Vec<String> = f.p.iter().map(|s| (*s).to_string()).collect();
        let g_domains: Vec<String> = f.g.iter().map(|s| (*s).to_string()).collect();
        let rows = self
            .db
            .casbin_load_filtered(&p_domains, &g_domains)
            .await
            .map_err(adapter_err)?;
        load_rows_into_model(m, rows);
        self.is_filtered = true;
        Ok(())
    }

    async fn save_policy(&mut self, m: &mut dyn Model) -> CasbinResult<()> {
        let mut rows = Vec::new();
        for sec in ["p", "g"] {
            if let Some(ast_map) = m.get_model().get(sec) {
                for (ptype, ast) in ast_map {
                    for rule in ast.get_policy() {
                        rows.push(to_row(ptype, rule));
                    }
                }
            }
        }
        self.db.casbin_save_all(&rows).await.map_err(adapter_err)
    }

    async fn clear_policy(&mut self) -> CasbinResult<()> {
        self.db.casbin_clear_all().await.map_err(adapter_err)
    }

    fn is_filtered(&self) -> bool {
        self.is_filtered
    }

    async fn add_policy(
        &mut self,
        _sec: &str,
        ptype: &str,
        rule: Vec<String>,
    ) -> CasbinResult<bool> {
        self.db
            .casbin_add_policy(&to_row(ptype, &rule))
            .await
            .map_err(adapter_err)
    }

    async fn add_policies(
        &mut self,
        _sec: &str,
        ptype: &str,
        rules: Vec<Vec<String>>,
    ) -> CasbinResult<bool> {
        let rows: Vec<CasbinRuleRow> = rules.iter().map(|r| to_row(ptype, r)).collect();
        if let Some(tx) = &self.tx {
            let mut guard = tx.lock().await;
            NodeDb::casbin_add_policies_tx(&mut guard, &rows)
                .await
                .map_err(adapter_err)
        } else {
            self.db
                .casbin_add_policies(&rows)
                .await
                .map_err(adapter_err)
        }
    }

    async fn remove_policy(
        &mut self,
        _sec: &str,
        ptype: &str,
        rule: Vec<String>,
    ) -> CasbinResult<bool> {
        self.db
            .casbin_remove_policy(&to_row(ptype, &rule))
            .await
            .map_err(adapter_err)
    }

    async fn remove_policies(
        &mut self,
        _sec: &str,
        ptype: &str,
        rules: Vec<Vec<String>>,
    ) -> CasbinResult<bool> {
        let rows: Vec<CasbinRuleRow> = rules.iter().map(|r| to_row(ptype, r)).collect();
        self.db
            .casbin_remove_policies(&rows)
            .await
            .map_err(adapter_err)
    }

    async fn remove_filtered_policy(
        &mut self,
        _sec: &str,
        ptype: &str,
        field_index: usize,
        field_values: Vec<String>,
    ) -> CasbinResult<bool> {
        self.db
            .casbin_remove_filtered_policy(ptype, field_index, field_values)
            .await
            .map_err(adapter_err)
    }
}
