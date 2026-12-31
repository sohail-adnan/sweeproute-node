//! Built-in default Casbin RBAC policy matrix per scope.

use super::{Action, Resource, Role, Scope};

pub(super) fn default_rules_for_scope(scope: Scope) -> Vec<(Role, Resource, Action)> {
    let mut rules = Vec::new();
    match scope {
        Scope::Tenant => {
            for policy_role in [Role::Root, Role::OperatorAdmin] {
                for resource in Resource::ALL {
                    for action in Action::ALL {
                        rules.push((policy_role, resource, action));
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
                Resource::Fiat,
                Resource::Wallet,
                Resource::RailIdentity,
                Resource::Whop,
            ] {
                for action in [
                    Action::Read,
                    Action::Create,
                    Action::Update,
                    Action::Disable,
                    Action::Enable,
                    Action::Rotate,
                ] {
                    rules.push((Role::MerchantAdmin, resource, action));
                }
            }
            rules.push((Role::MerchantAdmin, Resource::Payout, Action::Approve));
            for action in [Action::Read, Action::Create] {
                rules.push((Role::MerchantAdmin, Resource::File, action));
            }
            rules.push((Role::MerchantAdmin, Resource::Policy, Action::Read));
            rules.push((Role::MerchantAdmin, Resource::FeeRecord, Action::Read));
            for (resource, action) in [
                (Resource::Invoice, Action::Create),
                (Resource::Invoice, Action::Read),
                (Resource::Project, Action::Read),
                (Resource::Fiat, Action::Read),
                (Resource::Wallet, Action::Read),
                (Resource::RailIdentity, Action::Read),
                (Resource::Whop, Action::Read),
                (Resource::FeeRecord, Action::Read),
                (Resource::Policy, Action::Read),
            ] {
                rules.push((Role::ProjectLead, resource, action));
            }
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
                Resource::Whop,
                Resource::FeeRecord,
                Resource::File,
                Resource::Policy,
            ] {
                rules.push((Role::Viewer, resource, Action::Read));
            }
        }
    }
    rules
}
