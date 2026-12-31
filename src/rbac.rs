//! Typed Casbin RBAC with tenant and project domains.
//!
//! Claims carry `tenant_id` + `role` but no project binding. Operator roles
//! are grouped in `tenant:{tenant_id}` from claims; merchant-scoped roles
//! only get a grouping in `tenant:{tenant_id}:project:{project_id}` from a
//! `user_project_memberships` row. No row means no grouping means deny.

use std::str::FromStr;

#[cfg(test)]
use casbin::StringAdapter;
use casbin::{CoreApi, DefaultModel, Enforcer, Filter, MgmtApi};
use serde::Serialize;
use uuid::Uuid;

use crate::auth::SessionClaims;
use crate::db::NodeDb;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownRbacValue;

impl std::fmt::Display for UnknownRbacValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("unknown RBAC value")
    }
}

impl std::error::Error for UnknownRbacValue {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Root,
    OperatorAdmin,
    MerchantAdmin,
    ProjectLead,
    Viewer,
}

impl Role {
    pub const ALL: [Role; 5] = [
        Role::Root,
        Role::OperatorAdmin,
        Role::MerchantAdmin,
        Role::ProjectLead,
        Role::Viewer,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Role::Root => "root",
            Role::OperatorAdmin => "operator_admin",
            Role::MerchantAdmin => "merchant_admin",
            Role::ProjectLead => "project_lead",
            Role::Viewer => "viewer",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Role::Root => "Root",
            Role::OperatorAdmin => "Operator admin",
            Role::MerchantAdmin => "Merchant admin",
            Role::ProjectLead => "Project lead",
            Role::Viewer => "Viewer",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Role::Root => "Full tenant control including operator setup and RBAC policy.",
            Role::OperatorAdmin => "Day-to-day node operations across the tenant.",
            Role::MerchantAdmin => "Manages assigned merchant projects, wallets, and payouts.",
            Role::ProjectLead => "Creates and reads invoices and reads assigned project state.",
            Role::Viewer => "Read-only access to assigned project business records.",
        }
    }

    pub(crate) const fn scope(self) -> Scope {
        if self.is_tenant_scoped() {
            Scope::Tenant
        } else {
            Scope::Project
        }
    }

    pub const fn is_tenant_scoped(self) -> bool {
        matches!(self, Role::Root | Role::OperatorAdmin)
    }

    pub const fn is_project_scoped(self) -> bool {
        matches!(self, Role::MerchantAdmin | Role::ProjectLead | Role::Viewer)
    }

    pub const fn is_root(self) -> bool {
        matches!(self, Role::Root)
    }
}

impl FromStr for Role {
    type Err = UnknownRbacValue;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "root" => Ok(Role::Root),
            "operator_admin" => Ok(Role::OperatorAdmin),
            "merchant_admin" => Ok(Role::MerchantAdmin),
            "project_lead" => Ok(Role::ProjectLead),
            "viewer" => Ok(Role::Viewer),
            _ => Err(UnknownRbacValue),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    Merchant,
    Project,
    Invoice,
    User,
    ApiKey,
    Sweep,
    Payout,
    RemotePatch,
    SecretRotation,
    Collector,
    CardOnramp,
    SmartBridge,
    Fiat,
    Dashboard,
    Shopify,
    Wallet,
    RailIdentity,
    FeeRecord,
    Policy,
    File,
    Blacklist,
    Whop,
}

impl Resource {
    pub const ALL: [Resource; 22] = [
        Resource::Merchant,
        Resource::Project,
        Resource::Invoice,
        Resource::User,
        Resource::ApiKey,
        Resource::Sweep,
        Resource::Payout,
        Resource::RemotePatch,
        Resource::SecretRotation,
        Resource::Collector,
        Resource::CardOnramp,
        Resource::SmartBridge,
        Resource::Fiat,
        Resource::Dashboard,
        Resource::Shopify,
        Resource::Wallet,
        Resource::RailIdentity,
        Resource::FeeRecord,
        Resource::Policy,
        Resource::File,
        Resource::Blacklist,
        Resource::Whop,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Resource::Merchant => "merchant",
            Resource::Project => "project",
            Resource::Invoice => "invoice",
            Resource::User => "user",
            Resource::ApiKey => "api_key",
            Resource::Sweep => "sweep",
            Resource::Payout => "payout",
            Resource::RemotePatch => "remote_patch",
            Resource::SecretRotation => "secret_rotation",
            Resource::Collector => "collector",
            Resource::CardOnramp => "card_onramp",
            Resource::SmartBridge => "smart_bridge",
            Resource::Fiat => "fiat",
            Resource::Dashboard => "dashboard",
            Resource::Shopify => "shopify",
            Resource::Wallet => "wallet",
            Resource::RailIdentity => "rail_identity",
            Resource::FeeRecord => "fee_record",
            Resource::Policy => "policy",
            Resource::File => "file",
            Resource::Blacklist => "blacklist",
            Resource::Whop => "whop",
        }
    }
}

impl FromStr for Resource {
    type Err = UnknownRbacValue;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "merchant" => Ok(Resource::Merchant),
            "project" => Ok(Resource::Project),
            "invoice" => Ok(Resource::Invoice),
            "user" => Ok(Resource::User),
            "api_key" => Ok(Resource::ApiKey),
            "sweep" => Ok(Resource::Sweep),
            "payout" => Ok(Resource::Payout),
            "remote_patch" => Ok(Resource::RemotePatch),
            "secret_rotation" => Ok(Resource::SecretRotation),
            "collector" => Ok(Resource::Collector),
            "card_onramp" => Ok(Resource::CardOnramp),
            "smart_bridge" => Ok(Resource::SmartBridge),
            "fiat" => Ok(Resource::Fiat),
            "dashboard" => Ok(Resource::Dashboard),
            "shopify" => Ok(Resource::Shopify),
            "wallet" => Ok(Resource::Wallet),
            "rail_identity" => Ok(Resource::RailIdentity),
            "fee_record" => Ok(Resource::FeeRecord),
            "policy" => Ok(Resource::Policy),
            "file" => Ok(Resource::File),
            "blacklist" => Ok(Resource::Blacklist),
            "whop" => Ok(Resource::Whop),
            _ => Err(UnknownRbacValue),
        }
    }
}

pub(crate) const NODE_SCOPE_RESOURCES: [Resource; 4] = [
    Resource::SecretRotation,
    Resource::Collector,
    Resource::RemotePatch,
    Resource::Sweep,
];

/// Returns `true` for resources that act on the node itself rather than on
/// tenant data (DESIGN §2 D5). Tenant-domain authorization for these resources
/// additionally requires an `operator` or `hybrid` tenant.
pub(crate) fn is_node_scope_resource(resource: Resource) -> bool {
    NODE_SCOPE_RESOURCES.contains(&resource)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Read,
    Create,
    Update,
    Disable,
    Enable,
    Rotate,
    Invite,
    Approve,
}

impl Action {
    pub const ALL: [Action; 8] = [
        Action::Read,
        Action::Create,
        Action::Update,
        Action::Disable,
        Action::Enable,
        Action::Rotate,
        Action::Invite,
        Action::Approve,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Action::Read => "read",
            Action::Create => "create",
            Action::Update => "update",
            Action::Disable => "disable",
            Action::Enable => "enable",
            Action::Rotate => "rotate",
            Action::Invite => "invite",
            Action::Approve => "approve",
        }
    }
}

impl FromStr for Action {
    type Err = UnknownRbacValue;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "read" => Ok(Action::Read),
            "create" => Ok(Action::Create),
            "update" => Ok(Action::Update),
            "disable" => Ok(Action::Disable),
            "enable" => Ok(Action::Enable),
            "rotate" => Ok(Action::Rotate),
            "invite" => Ok(Action::Invite),
            "approve" => Ok(Action::Approve),
            _ => Err(UnknownRbacValue),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Tenant,
    Project,
}

impl Scope {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Scope::Tenant => "tenant",
            Scope::Project => "project",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyTuple {
    pub scope: String,
    pub role: String,
    pub domain: String,
    pub resource: String,
    pub action: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PermissionPair {
    pub resource: String,
    pub action: String,
}

const MODEL: &str = r"
[request_definition]
r = sub, dom, obj, act

[policy_definition]
p = sub, dom, obj, act

[role_definition]
g = _, _, _

[policy_effect]
e = some(where (p.eft == allow))

[matchers]
m = g(r.sub, p.sub, r.dom) && r.dom == p.dom && r.obj == p.obj && r.act == p.act
";

pub fn tenant_domain(tenant_id: Uuid) -> String {
    format!("tenant:{tenant_id}")
}

pub fn project_domain(tenant_id: Uuid, project_id: Uuid) -> String {
    format!("tenant:{tenant_id}:project:{project_id}")
}

fn project_id_from_domain(domain: &str, tenant_id: Uuid) -> Option<Uuid> {
    let prefix = format!("tenant:{tenant_id}:project:");
    let project_id = domain.strip_prefix(&prefix)?.parse::<Uuid>().ok()?;
    (domain == project_domain(tenant_id, project_id)).then_some(project_id)
}

/// Chooses the domain scope for a project-aware request: operators use the
/// tenant domain, merchant-scoped roles require a project domain (and then
/// a membership row inside `authorize`). Unknown roles fail closed.
pub fn domain_for_project(claims: &SessionClaims, project_id: Uuid) -> Option<String> {
    let role = claims.role.parse::<Role>().ok()?;
    if role.is_tenant_scoped() {
        Some(tenant_domain(claims.tenant_id))
    } else if role.is_project_scoped() {
        Some(project_domain(claims.tenant_id, project_id))
    } else {
        None
    }
}

use defaults::default_rules_for_scope;

#[cfg(test)]
fn format_policy_text(
    rules: &[(String, String, String)],
    domain: &str,
    grouping: Option<(&str, Role)>,
) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for (role, resource, action) in rules {
        let _ = writeln!(text, "p, {role}, {domain}, {resource}, {action}");
    }
    if let Some((subject, role)) = grouping {
        let _ = writeln!(text, "g, {subject}, {}, {domain}", role.as_str());
    }
    text
}

#[cfg(test)]
async fn build_enforcer(policy: String) -> Option<Enforcer> {
    let model = DefaultModel::from_str(MODEL).await.ok()?;
    let adapter = StringAdapter::new(policy);
    Enforcer::new(model, adapter).await.ok()
}

pub(crate) fn scope_domain(tenant_id: Uuid, scope: Scope) -> String {
    match scope {
        Scope::Tenant => tenant_domain(tenant_id),
        Scope::Project => format!("tenant:{tenant_id}:project:*"),
    }
}

async fn load_scope_enforcer(
    db: &NodeDb,
    tenant_id: Uuid,
    domain: &str,
    scope: Scope,
    grouping: Option<(&str, Role)>,
) -> Option<Enforcer> {
    let adapter = adapter::SqlxCasbinAdapter::new(db.clone());
    #[cfg(test)]
    let initialized = adapter
        .has_tenant_policies(tenant_id)
        .await
        .unwrap_or(false);
    #[cfg(not(test))]
    let Ok(initialized) = adapter.has_tenant_policies(tenant_id).await
    else {
        return None;
    };

    let model = DefaultModel::from_str(MODEL).await.ok()?;
    let mut enforcer = Enforcer::new(model, adapter).await.ok()?;

    if initialized {
        let storage_domain = scope_domain(tenant_id, scope);
        enforcer
            .load_filtered_policy(Filter {
                p: vec![storage_domain.as_str()],
                g: vec![],
            })
            .await
            .ok()?;

        // Project-scope policies are stored under `tenant:{id}:project:*`.
        // When enforcing for a concrete project domain, expand them in-memory
        // with auto_save disabled so concrete project domains are never written
        // back to `casbin_rule`.
        if domain != storage_domain {
            enforcer.enable_auto_save(false);
            let expanded: Vec<Vec<String>> = enforcer
                .get_policy()
                .into_iter()
                .filter(|r| r.len() >= 4)
                .map(|r| vec![r[0].clone(), domain.to_string(), r[2].clone(), r[3].clone()])
                .collect();
            enforcer.clear_policy().await.ok()?;
            if !expanded.is_empty() {
                enforcer.add_policies(expanded).await.ok()?;
            }
            enforcer.enable_auto_save(true);
        }
    } else {
        // Uninitialized tenant: fall back to built-in default matrix in-memory
        // without persisting until the first mutation.
        enforcer.enable_auto_save(false);
        let casbin_rules: Vec<Vec<String>> = default_rules_for_scope(scope)
            .into_iter()
            .map(|(r, res, act)| {
                vec![
                    r.as_str().to_string(),
                    domain.to_string(),
                    res.as_str().to_string(),
                    act.as_str().to_string(),
                ]
            })
            .collect();
        if !casbin_rules.is_empty() {
            enforcer.add_policies(casbin_rules).await.ok()?;
        }
        enforcer.enable_auto_save(true);
    }

    if let Some((subject, role)) = grouping {
        enforcer.enable_auto_save(false);
        enforcer
            .add_grouping_policy(vec![
                subject.to_string(),
                role.as_str().to_string(),
                domain.to_string(),
            ])
            .await
            .ok()?;
        enforcer.enable_auto_save(true);
    }
    Some(enforcer)
}

/// Seeds the built-in default policy matrix for `tenant_id` into `casbin_rule`
/// through Casbin's `MgmtApi` (`add_policies` with `auto_save` enabled) if the
/// tenant has no persisted policies yet.
pub(crate) async fn seed_tenant_defaults_if_uninitialized(
    db: &NodeDb,
    tenant_id: Uuid,
) -> Result<(), String> {
    let adapter = adapter::SqlxCasbinAdapter::new(db.clone());
    if adapter.has_tenant_policies(tenant_id).await? {
        return Ok(());
    }

    let model = DefaultModel::from_str(MODEL)
        .await
        .map_err(|e| e.to_string())?;
    let mut enforcer = Enforcer::new(model, adapter.clone())
        .await
        .map_err(|e| e.to_string())?;

    let mut rules = Vec::new();
    for scope in [Scope::Tenant, Scope::Project] {
        let dom = scope_domain(tenant_id, scope);
        for (role, resource, action) in default_rules_for_scope(scope) {
            rules.push(vec![
                role.as_str().to_string(),
                dom.clone(),
                resource.as_str().to_string(),
                action.as_str().to_string(),
            ]);
        }
    }
    if !rules.is_empty() {
        enforcer
            .add_policies(rules)
            .await
            .map_err(|e| e.to_string())?;
    }
    adapter.mark_tenant_initialized(tenant_id).await?;
    Ok(())
}

/// Seeds a newly provisioned merchant tenant's default Casbin policies inside
/// the provisioning transaction through the MT-1 adapter: tenant-scope defaults
/// minus the D5 node-scope resource set, plus project-scope defaults as-is.
pub(crate) async fn seed_merchant_tenant_defaults_tx(
    db: &NodeDb,
    tx: crate::db::DbTx,
    tenant_id: Uuid,
) -> Result<(), String> {
    let adapter = adapter::SqlxCasbinAdapter::new_tx(db.clone(), tx);
    let model = DefaultModel::from_str(MODEL)
        .await
        .map_err(|e| e.to_string())?;
    let mut enforcer = Enforcer::new(model, adapter.clone())
        .await
        .map_err(|e| e.to_string())?;

    let mut rules = Vec::new();
    for scope in [Scope::Tenant, Scope::Project] {
        let dom = scope_domain(tenant_id, scope);
        for (role, resource, action) in default_rules_for_scope(scope) {
            if scope == Scope::Tenant && is_node_scope_resource(resource) {
                continue;
            }
            rules.push(vec![
                role.as_str().to_string(),
                dom.clone(),
                resource.as_str().to_string(),
                action.as_str().to_string(),
            ]);
        }
    }
    if !rules.is_empty() {
        enforcer
            .add_policies(rules)
            .await
            .map_err(|e| e.to_string())?;
    }
    adapter.mark_tenant_initialized(tenant_id).await?;
    Ok(())
}

#[cfg(test)]
async fn enforce_role(
    role: Role,
    subject: &str,
    domain: &str,
    scope: Scope,
    resource: Resource,
    action: Action,
) -> bool {
    let rules: Vec<(String, String, String)> = default_rules_for_scope(scope)
        .into_iter()
        .map(|(r, res, act)| {
            (
                r.as_str().to_string(),
                res.as_str().to_string(),
                act.as_str().to_string(),
            )
        })
        .collect();
    let Some(enforcer) =
        build_enforcer(format_policy_text(&rules, domain, Some((subject, role)))).await
    else {
        return false;
    };
    enforcer
        .enforce((
            subject.to_string(),
            domain.to_string(),
            resource.as_str().to_string(),
            action.as_str().to_string(),
        ))
        .unwrap_or(false)
}

async fn enforce_role_with_db(
    db: &NodeDb,
    tenant_id: Uuid,
    role: Role,
    subject: &str,
    domain: &str,
    scope: Scope,
    resource: Resource,
    action: Action,
) -> bool {
    let Some(enforcer) =
        load_scope_enforcer(db, tenant_id, domain, scope, Some((subject, role))).await
    else {
        return false;
    };
    enforcer
        .enforce((
            subject.to_string(),
            domain.to_string(),
            resource.as_str().to_string(),
            action.as_str().to_string(),
        ))
        .unwrap_or(false)
}

#[cfg(test)]
async fn decide_strings(role: &str, resource: &str, action: &str, scope: Scope) -> bool {
    let Ok(role) = role.parse::<Role>() else {
        return false;
    };
    let Ok(resource) = resource.parse::<Resource>() else {
        return false;
    };
    let Ok(action) = action.parse::<Action>() else {
        return false;
    };
    let domain = match scope {
        Scope::Tenant => "tenant:00000000-0000-0000-0000-000000000000",
        Scope::Project => {
            "tenant:00000000-0000-0000-0000-000000000000:project:00000000-0000-0000-0000-000000000001"
        }
    };
    enforce_role(role, "unit-user", domain, scope, resource, action).await
}

/// Authorizes one request. Per-authorize enforcer construction is used
/// instead of a shared enforcer because casbin 3.0.0's grouping-policy API
/// is async/mutating; rebuilding from static model/policy strings guarantees
/// no grouping is ever cached across users or requests.
pub async fn authorize(
    db: &NodeDb,
    claims: &SessionClaims,
    resource: Resource,
    action: Action,
    domain: &str,
) -> bool {
    let Ok(role) = claims.role.parse::<Role>() else {
        return false;
    };
    let subject = claims.user_id.to_string();
    if role.is_tenant_scoped() {
        if domain != tenant_domain(claims.tenant_id) {
            return false;
        }
        if is_node_scope_resource(resource) {
            let Ok(Some(tenant)) = db.get_tenant(claims.tenant_id).await else {
                return false;
            };
            if !matches!(tenant.mode.as_str(), "operator" | "hybrid") {
                return false;
            }
        }
        return enforce_role_with_db(
            db,
            claims.tenant_id,
            role,
            &subject,
            domain,
            Scope::Tenant,
            resource,
            action,
        )
        .await;
    }
    if !role.is_project_scoped() {
        return false;
    }
    let Some(project_id) = project_id_from_domain(domain, claims.tenant_id) else {
        return false;
    };
    let membership: crate::db::ProjectMembership = match db
        .get_membership(claims.tenant_id, claims.user_id, project_id)
        .await
    {
        Ok(Some(membership)) => membership,
        _ => return false,
    };
    let Ok(membership_role) = membership.role.parse::<Role>() else {
        return false;
    };
    if !membership_role.is_project_scoped() {
        return false;
    }
    enforce_role_with_db(
        db,
        claims.tenant_id,
        membership_role,
        &subject,
        domain,
        Scope::Project,
        resource,
        action,
    )
    .await
}

/// Authorizes an operator action in the caller's tenant domain.
pub async fn authorize_tenant(
    db: &NodeDb,
    claims: &SessionClaims,
    resource: Resource,
    action: Action,
) -> bool {
    let domain = tenant_domain(claims.tenant_id);
    authorize(db, claims, resource, action, &domain).await
}

/// Authorizes merchant provisioning (`POST /api/merchants`): tenant-domain
/// `(Merchant, Create)` must be granted AND the caller's tenant mode must be
/// `operator` or `hybrid`. Kept in `rbac` so handlers never inspect tenant
/// modes or role strings directly.
pub async fn authorize_provisioning(db: &NodeDb, claims: &SessionClaims) -> bool {
    let Ok(Some(tenant)) = db.get_tenant(claims.tenant_id).await else {
        return false;
    };
    if !matches!(tenant.mode.as_str(), "operator" | "hybrid") {
        return false;
    }
    authorize_tenant(db, claims, Resource::Merchant, Action::Create).await
}

/// Authorizes a dashboard read. Dashboard handlers only ever read
/// the caller's own tenant (every query is scoped to the claims
/// tenant), so the decision is: tenant-scoped roles must hold the
/// Dashboard grant in their tenant policy, and project-scoped
/// roles read their own tenant's dashboard — the live smoke
/// contract proves a viewer reads the overview with a valid
/// session. Unknown roles fail closed. Tenant-domain policy itself
/// is unchanged: project-scoped roles gain no tenant policy lines.
pub async fn authorize_dashboard_read(db: &NodeDb, claims: &SessionClaims) -> bool {
    let Ok(role) = claims.role.parse::<Role>() else {
        return false;
    };
    if role.is_tenant_scoped() {
        return authorize_tenant(db, claims, Resource::Dashboard, Action::Read).await;
    }
    role.is_project_scoped()
}

/// Authorizes a project-aware action: operators use their tenant domain,
/// merchant-scoped roles only through a membership in that project domain.
pub async fn authorize_project(
    db: &NodeDb,
    claims: &SessionClaims,
    resource: Resource,
    action: Action,
    project_id: Uuid,
) -> bool {
    let Some(domain) = domain_for_project(claims, project_id) else {
        return false;
    };
    authorize(db, claims, resource, action, &domain).await
}

/// Authorizes a merchant-only project action (item K).
///
/// Merchant routes act on the merchant's own money, so
/// tenant-scoped operator roles are refused even though their
/// tenant policy is broad: the decision is made here, inside
/// the RBAC module, by demanding the project domain itself.
/// A tenant-scoped role can never satisfy a project-domain
/// request (its grouping lives in the tenant domain), and a
/// project-scoped role still needs its membership row.
/// Handlers must call this instead of checking role strings
/// inline — permissions live only in this module.
#[cfg(feature = "fiat")]
pub async fn authorize_project_merchant_only(
    db: &NodeDb,
    claims: &SessionClaims,
    resource: Resource,
    action: Action,
    project_id: Uuid,
) -> bool {
    let domain = project_domain(claims.tenant_id, project_id);
    authorize(db, claims, resource, action, &domain).await
}

mod adapter;
mod defaults;
mod mgmt;
pub use mgmt::{
    caller_permissions, list_enforced_policies, mutate_role_permission, role_permissions,
};

#[cfg(test)]
mod tests;
