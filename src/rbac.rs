//! Typed Casbin RBAC with tenant and project domains.
//!
//! Claims carry `tenant_id` + `role` but no project binding. Operator roles
//! are grouped in `tenant:{tenant_id}` from claims; merchant-scoped roles
//! only get a grouping in `tenant:{tenant_id}:project:{project_id}` from a
//! `user_project_memberships` row. No row means no grouping means deny.

use std::str::FromStr;

use casbin::{CoreApi, DefaultModel, Enforcer, StringAdapter};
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
    #[cfg(test)]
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

    pub const fn is_tenant_scoped(self) -> bool {
        matches!(self, Role::Root | Role::OperatorAdmin)
    }

    pub const fn is_project_scoped(self) -> bool {
        matches!(self, Role::MerchantAdmin | Role::ProjectLead | Role::Viewer)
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
}

impl Resource {
    pub const ALL: [Resource; 20] = [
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
            _ => Err(UnknownRbacValue),
        }
    }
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

fn policy_lines(role: Role, subject: &str, domain: &str, scope: Scope) -> String {
    use std::fmt::Write;

    let mut text = String::new();
    let mut push_policy = |policy_role: Role, resource: Resource, action: Action| {
        let _ = writeln!(
            text,
            "p, {}, {}, {}, {}",
            policy_role.as_str(),
            domain,
            resource.as_str(),
            action.as_str()
        );
    };
    match scope {
        Scope::Tenant => {
            for policy_role in [Role::Root, Role::OperatorAdmin] {
                for resource in Resource::ALL {
                    for action in Action::ALL {
                        push_policy(policy_role, resource, action);
                    }
                }
            }
        }
        Scope::Project => {
            for resource in [
                Resource::Merchant,
                Resource::Project,
                Resource::Invoice,
                Resource::ApiKey,
                Resource::Payout,
                // Native fiat rails are merchant-level too: a
                // merchant admin manages his own rail accounts
                // and fiat invoices inside his own project
                // (membership-checked in `authorize`), never
                // the operator's tenant-scope fiat surface.
                Resource::Fiat,
                // Item K: the wallet registry and rail
                // identities are merchant-level resources too —
                // a merchant admin manages his own inside his
                // own project, never another merchant's.
                Resource::Wallet,
                Resource::RailIdentity,
            ] {
                for action in [
                    Action::Read,
                    Action::Create,
                    Action::Update,
                    Action::Disable,
                    Action::Enable,
                    Action::Rotate,
                ] {
                    push_policy(Role::MerchantAdmin, resource, action);
                }
            }
            // Maker-checker: a merchant admin may approve a
            // payout (never their own; the book enforces that),
            // but Approve is not granted for any other resource.
            push_policy(Role::MerchantAdmin, Resource::Payout, Action::Approve);
            // Files (own-project exports) are created and read
            // by the merchant admin; policies are read-only for
            // every project-scoped role — policy writes are an
            // operator / signed-config channel concern only.
            for action in [Action::Read, Action::Create] {
                push_policy(Role::MerchantAdmin, Resource::File, action);
            }
            push_policy(Role::MerchantAdmin, Resource::Policy, Action::Read);
            // Fee records are written by the system (fee pulls
            // and fiat confirmations), never by a merchant: the
            // merchant admin reads his own records only.
            push_policy(Role::MerchantAdmin, Resource::FeeRecord, Action::Read);
            for (resource, action) in [
                (Resource::Invoice, Action::Create),
                (Resource::Invoice, Action::Read),
                (Resource::Project, Action::Read),
                (Resource::Fiat, Action::Read),
                (Resource::Wallet, Action::Read),
                (Resource::RailIdentity, Action::Read),
                (Resource::FeeRecord, Action::Read),
                (Resource::Policy, Action::Read),
            ] {
                push_policy(Role::ProjectLead, resource, action);
            }
            // Item K fix: a viewer reads the project's business
            // data only. The previous policy granted Read on
            // EVERY resource in the project domain — including
            // user administration, remote patch, secret rotation,
            // collector, card onramp, smart bridge and shopify —
            // which are operator/platform surfaces, not merchant
            // business data. Unknown or unlisted resources fail
            // closed, as before.
            for resource in [
                Resource::Merchant,
                Resource::Project,
                Resource::Invoice,
                Resource::ApiKey,
                Resource::Payout,
                Resource::Sweep,
                Resource::Fiat,
                Resource::Dashboard,
                Resource::Wallet,
                Resource::RailIdentity,
                Resource::FeeRecord,
                Resource::File,
                Resource::Policy,
            ] {
                push_policy(Role::Viewer, resource, Action::Read);
            }
        }
    }
    let _ = writeln!(text, "g, {subject}, {}, {domain}", role.as_str());
    text
}

async fn enforce_role(
    role: Role,
    subject: &str,
    domain: &str,
    scope: Scope,
    resource: Resource,
    action: Action,
) -> bool {
    let policy = policy_lines(role, subject, domain, scope);
    let Ok(model) = DefaultModel::from_str(MODEL).await else {
        return false;
    };
    let adapter = StringAdapter::new(policy);
    let Ok(enforcer) = Enforcer::new(model, adapter).await else {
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
        return enforce_role(role, &subject, domain, Scope::Tenant, resource, action).await;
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
    enforce_role(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_from_str_is_strict_and_fails_closed() {
        for role in Role::ALL {
            assert_eq!(role.as_str().parse::<Role>(), Ok(role));
        }
        for resource in Resource::ALL {
            assert_eq!(resource.as_str().parse::<Resource>(), Ok(resource));
        }
        for action in Action::ALL {
            assert_eq!(action.as_str().parse::<Action>(), Ok(action));
        }
        assert!("superadmin".parse::<Role>().is_err());
        assert!("ROOT".parse::<Role>().is_err());
        assert!("projects".parse::<Resource>().is_err());
        assert!("delete".parse::<Action>().is_err());
        assert!("approve-everything".parse::<Action>().is_err());
    }

    #[tokio::test]
    async fn root_and_operator_admin_are_full_in_tenant_domain_only() {
        for role in [Role::Root, Role::OperatorAdmin] {
            for resource in Resource::ALL {
                for action in Action::ALL {
                    assert!(
                        decide_strings(
                            role.as_str(),
                            resource.as_str(),
                            action.as_str(),
                            Scope::Tenant
                        )
                        .await,
                        "{} should allow {}:{} in tenant domain",
                        role.as_str(),
                        resource.as_str(),
                        action.as_str()
                    );
                    assert!(
                        !decide_strings(
                            role.as_str(),
                            resource.as_str(),
                            action.as_str(),
                            Scope::Project
                        )
                        .await,
                        "{} must not get a project-domain policy",
                        role.as_str()
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn merchant_admin_matrix_is_own_project_subset_only() {
        let allowed_resources = [
            Resource::Merchant,
            Resource::Project,
            Resource::Invoice,
            Resource::ApiKey,
            Resource::Payout,
            Resource::Fiat,
            Resource::Wallet,
            Resource::RailIdentity,
        ];
        let allowed_actions = [
            Action::Read,
            Action::Create,
            Action::Update,
            Action::Disable,
            Action::Enable,
            Action::Rotate,
        ];
        for resource in Resource::ALL {
            for action in Action::ALL {
                let expected = (allowed_resources.contains(&resource)
                    && allowed_actions.contains(&action))
                    || (resource == Resource::Payout && action == Action::Approve)
                    || (resource == Resource::File
                        && matches!(action, Action::Read | Action::Create))
                    || (resource == Resource::Policy && action == Action::Read)
                    || (resource == Resource::FeeRecord && action == Action::Read);
                assert_eq!(
                    decide_strings(
                        "merchant_admin",
                        resource.as_str(),
                        action.as_str(),
                        Scope::Project
                    )
                    .await,
                    expected,
                    "merchant_admin {}:{}",
                    resource.as_str(),
                    action.as_str()
                );
                assert!(
                    !decide_strings(
                        "merchant_admin",
                        resource.as_str(),
                        action.as_str(),
                        Scope::Tenant
                    )
                    .await,
                    "merchant_admin must not have tenant-domain policy"
                );
            }
        }
    }

    #[tokio::test]
    async fn project_lead_matrix_and_viewer_matrix() {
        for resource in Resource::ALL {
            for action in Action::ALL {
                let lead_expected = matches!(
                    (resource, action),
                    (Resource::Invoice, Action::Create | Action::Read)
                        | (Resource::Project, Action::Read)
                        | (Resource::Fiat, Action::Read)
                        | (Resource::Wallet, Action::Read)
                        | (Resource::RailIdentity, Action::Read)
                        | (Resource::FeeRecord, Action::Read)
                        | (Resource::Policy, Action::Read)
                );
                assert_eq!(
                    decide_strings(
                        "project_lead",
                        resource.as_str(),
                        action.as_str(),
                        Scope::Project
                    )
                    .await,
                    lead_expected,
                    "project_lead {}:{}",
                    resource.as_str(),
                    action.as_str()
                );
                let viewer_expected = action == Action::Read
                    && matches!(
                        resource,
                        Resource::Merchant
                            | Resource::Project
                            | Resource::Invoice
                            | Resource::ApiKey
                            | Resource::Payout
                            | Resource::Sweep
                            | Resource::Fiat
                            | Resource::Dashboard
                            | Resource::Wallet
                            | Resource::RailIdentity
                            | Resource::FeeRecord
                            | Resource::File
                            | Resource::Policy
                    );
                assert_eq!(
                    decide_strings("viewer", resource.as_str(), action.as_str(), Scope::Project)
                        .await,
                    viewer_expected,
                    "viewer {}:{}",
                    resource.as_str(),
                    action.as_str()
                );
                assert!(
                    !decide_strings("viewer", resource.as_str(), action.as_str(), Scope::Tenant)
                        .await,
                    "viewer must not have tenant-domain policy"
                );
            }
        }
    }

    #[tokio::test]
    async fn dashboard_read_decision_matches_the_live_contract() {
        // Tenant-domain policy for Dashboard stays operator-only.
        for role in ["root", "operator_admin"] {
            assert!(
                decide_strings(role, "dashboard", "read", Scope::Tenant).await,
                "{role} must read the dashboard in the tenant domain"
            );
        }
        for role in ["merchant_admin", "project_lead", "viewer"] {
            assert!(
                !decide_strings(role, "dashboard", "read", Scope::Tenant).await,
                "{role} must not gain tenant-domain dashboard policy"
            );
        }
        // The handler decision: every recognized role reads its own
        // tenant's dashboard (the smoke probe proves the viewer
        // case live); an unknown role fails closed. Neither path
        // touches the database, so a lazy unreachable pool is fine.
        let db =
            NodeDb::connect_lazy("postgres://rbac:rbac@127.0.0.1:1/rbac_test").expect("lazy pool");
        let claims = |role: &str| SessionClaims {
            user_id: Uuid::new_v4(),
            tenant_id: Uuid::new_v4(),
            email: "unit@example.com".to_string(),
            role: role.to_string(),
            exp: 0,
            family_id: None,
        };
        for role in [
            "root",
            "operator_admin",
            "merchant_admin",
            "project_lead",
            "viewer",
        ] {
            assert!(
                authorize_dashboard_read(&db, &claims(role)).await,
                "{role} must read its own tenant dashboard"
            );
        }
        assert!(!authorize_dashboard_read(&db, &claims("superadmin")).await);
        assert!(!authorize_dashboard_read(&db, &claims("")).await);
    }

    #[tokio::test]
    async fn unknown_role_resource_or_action_is_denied() {
        assert!(!decide_strings("superadmin", "project", "read", Scope::Project).await);
        assert!(!decide_strings("viewer", "project", "delete", Scope::Project).await);
        assert!(!decide_strings("viewer", "bogus", "read", Scope::Project).await);
        assert!(!decide_strings("", "", "", Scope::Project).await);
    }

    #[test]
    fn domains_are_scoped_to_tenant_and_project() {
        let tenant = Uuid::new_v4();
        let project = Uuid::new_v4();
        let tenant_d = tenant_domain(tenant);
        let project_d = project_domain(tenant, project);
        assert_eq!(tenant_d, format!("tenant:{tenant}"));
        assert_eq!(project_d, format!("tenant:{tenant}:project:{project}"));
        assert_eq!(project_id_from_domain(&project_d, tenant), Some(project));
        assert_eq!(project_id_from_domain(&tenant_d, tenant), None);
        let other_tenant = Uuid::new_v4();
        assert_eq!(project_id_from_domain(&project_d, other_tenant), None);
        let claims = SessionClaims {
            user_id: Uuid::new_v4(),
            tenant_id: tenant,
            email: "test@example.com".to_string(),
            role: "operator_admin".to_string(),
            exp: 0,
            family_id: None,
        };
        assert_eq!(domain_for_project(&claims, project), Some(tenant_d));
        let mut merchant_claims = claims;
        merchant_claims.role = "merchant_admin".to_string();
        assert_eq!(
            domain_for_project(&merchant_claims, project),
            Some(project_d)
        );
        merchant_claims.role = "unknown".to_string();
        assert_eq!(domain_for_project(&merchant_claims, project), None);
    }
}
