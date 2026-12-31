//! Tenant and project scope for wallet-registry entries and queries.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{RegistryAuditEntry, WalletRegistry};

/// Scope of a registry entry. Native bank rails exist at both
/// levels: operator-scope entries belong to the operator, and
/// merchant-scope entries belong to one merchant (tenant/project)
/// and carry that ownership on the entry itself. Every party —
/// platform/operator and each merchant alike — has its own main
/// stablecoin wallet at its own scope; a merchant's fiat fee
/// obligation is nevertheless pulled from the OPERATOR's main
/// wallet (the responsible party per the fee rule), with the pull
/// record naming the merchant and the invoice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "scope")]
pub enum WalletScope {
    /// Owned by the operator (or used as a tenant-level query filter).
    Operator {
        /// Owning tenant id (`None` for node-wide operator queries).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tenant_id: Option<Uuid>,
    },
    /// Owned by one merchant (tenant/project).
    Merchant {
        /// The owning merchant (project) id.
        merchant_id: String,
        /// Owning tenant id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tenant_id: Option<Uuid>,
    },
}

impl WalletScope {
    /// Operator-scope entry owned by `tenant_id`.
    #[must_use]
    pub fn operator(tenant_id: Uuid) -> Self {
        Self::Operator {
            tenant_id: Some(tenant_id),
        }
    }

    /// Node-wide operator query scope (sees all tenants on the node).
    #[must_use]
    pub fn node_operator() -> Self {
        Self::Operator { tenant_id: None }
    }

    /// Merchant-scope entry owned by `tenant_id` and `merchant_id` (project).
    #[must_use]
    pub fn merchant(tenant_id: Uuid, merchant_id: impl Into<String>) -> Self {
        Self::Merchant {
            merchant_id: merchant_id.into(),
            tenant_id: Some(tenant_id),
        }
    }

    /// The owning tenant id, when known.
    #[must_use]
    pub fn tenant_id(&self) -> Option<Uuid> {
        match self {
            Self::Operator { tenant_id } | Self::Merchant { tenant_id, .. } => *tenant_id,
        }
    }

    /// Whether this scope may touch an entry of `entry_scope`.
    /// Node-wide operator scope (`tenant_id: None`) may touch every entry;
    /// a tenant-scoped `Operator { tenant_id: Some(t) }` may touch only
    /// entries in tenant `t`; a merchant scope may touch only its own
    /// project entries in its own tenant.
    #[must_use]
    pub fn may_touch(&self, entry_scope: &WalletScope) -> bool {
        match (self, entry_scope) {
            (Self::Operator { tenant_id: None }, _) => true,
            (Self::Operator { tenant_id: Some(t) }, other) => other.tenant_id() == Some(*t),
            (
                Self::Merchant {
                    merchant_id: m1,
                    tenant_id: t1,
                },
                Self::Merchant {
                    merchant_id: m2,
                    tenant_id: t2,
                },
            ) => m1 == m2 && (t1.is_none() || t2.is_none() || t1 == t2),
            (Self::Merchant { .. }, Self::Operator { .. }) => false,
        }
    }
}

impl WalletRegistry {
    /// Audit entries visible to `scope`, in order.
    #[must_use]
    pub fn audit_scoped(&self, scope: &WalletScope) -> Vec<&RegistryAuditEntry> {
        match scope {
            WalletScope::Operator { tenant_id: None } => self.audit.iter().collect(),
            WalletScope::Operator { tenant_id: Some(t) } => self
                .audit
                .iter()
                .filter(|a| {
                    a.tenant_id == Some(*t)
                        || self
                            .entries
                            .get(&a.wallet_id)
                            .is_some_and(|e| e.scope.tenant_id() == Some(*t))
                })
                .collect(),
            WalletScope::Merchant {
                merchant_id,
                tenant_id,
            } => self
                .audit
                .iter()
                .filter(|a| {
                    self.entries.get(&a.wallet_id).is_some_and(|e| {
                        matches!(
                            &e.scope,
                            WalletScope::Merchant { merchant_id: m, tenant_id: et }
                            if m == merchant_id && (tenant_id.is_none() || et.is_none() || tenant_id == et)
                        )
                    })
                })
                .collect(),
        }
    }
}
