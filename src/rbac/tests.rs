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
        Resource::Whop,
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
                || (resource == Resource::File && matches!(action, Action::Read | Action::Create))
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
            let lead_expected = (resource == Resource::Invoice
                && matches!(action, Action::Create | Action::Read))
                || (action == Action::Read
                    && matches!(
                        resource,
                        Resource::Project
                            | Resource::Fiat
                            | Resource::Wallet
                            | Resource::RailIdentity
                            | Resource::Whop
                            | Resource::FeeRecord
                            | Resource::Policy
                    ));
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
                        | Resource::Whop
                        | Resource::FeeRecord
                        | Resource::File
                        | Resource::Policy
                );
            assert_eq!(
                decide_strings("viewer", resource.as_str(), action.as_str(), Scope::Project).await,
                viewer_expected,
                "viewer {}:{}",
                resource.as_str(),
                action.as_str()
            );
            assert!(
                !decide_strings("viewer", resource.as_str(), action.as_str(), Scope::Tenant).await,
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
    let db = NodeDb::connect_lazy("postgres://rbac:rbac@127.0.0.1:1/rbac_test").expect("lazy pool");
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

#[tokio::test]
async fn d5_node_scope_resources_deny_merchant_tenant_and_allow_operator_tenant() {
    let url = std::env::var("SWEEPROUTE_TEST_DATABASE_URL")
        .expect("SWEEPROUTE_TEST_DATABASE_URL must be set for RBAC D5 DB test");
    let suffix = format!("rbac_d5_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");

    let (op_tenant, op_root) = db
        .create_initial_setup(
            "op-tenant",
            "operator",
            "0x0000000000000000000000000000000000000001",
            "op-root@test.local",
            "hash",
        )
        .await
        .expect("op setup");
    let (merch_tenant, merch_root) = db
        .create_initial_setup(
            "merch-tenant",
            "merchant",
            "0x0000000000000000000000000000000000000001",
            "merch-root@test.local",
            "hash",
        )
        .await
        .expect("merch setup");

    let op_claims = SessionClaims {
        user_id: op_root.id,
        tenant_id: op_tenant.id,
        email: op_root.email,
        role: "root".to_string(),
        exp: 0,
        family_id: None,
    };
    let merch_claims = SessionClaims {
        user_id: merch_root.id,
        tenant_id: merch_tenant.id,
        email: merch_root.email,
        role: "root".to_string(),
        exp: 0,
        family_id: None,
    };

    for resource in [
        Resource::SecretRotation,
        Resource::Collector,
        Resource::RemotePatch,
        Resource::Sweep,
    ] {
        assert!(
            authorize_tenant(&db, &op_claims, resource, Action::Read).await,
            "operator tenant must allow {resource:?}:read",
        );
        assert!(
            !authorize_tenant(&db, &merch_claims, resource, Action::Read).await,
            "D5: merchant tenant must deny {resource:?}:read",
        );
    }
    assert!(
        authorize_provisioning(&db, &op_claims).await,
        "operator tenant root must be allowed to provision",
    );
    assert!(
        !authorize_provisioning(&db, &merch_claims).await,
        "merchant tenant root must be denied provisioning",
    );
    for action in [Action::Disable, Action::Enable] {
        assert!(
            authorize_tenant(&db, &merch_claims, Resource::Merchant, action).await,
            "merchant tenant root must be allowed merchant:{action:?} on own tenant",
        );
    }
    // Tenant-data resources remain allowed for merchant root in its own tenant.
    for resource in [
        Resource::Project,
        Resource::Invoice,
        Resource::User,
        Resource::Policy,
    ] {
        assert!(
            authorize_tenant(&db, &merch_claims, resource, Action::Read).await,
            "merchant tenant root must still read {resource:?}",
        );
    }

    // GET /api/rbac/me (caller_permissions) must match D5 + authorize_provisioning:
    // operator root sees node-scope + merchant:create; merchant root must not.
    let op_perms = crate::rbac::caller_permissions(&db, &op_claims).await;
    assert!(op_perms
        .iter()
        .any(|p| p.resource == "secret_rotation" && p.action == "read"));
    assert!(op_perms
        .iter()
        .any(|p| p.resource == "merchant" && p.action == "create"));

    let merch_perms = crate::rbac::caller_permissions(&db, &merch_claims).await;
    for forbidden in [
        ("secret_rotation", "read"),
        ("collector", "read"),
        ("remote_patch", "read"),
        ("sweep", "read"),
        ("merchant", "create"),
    ] {
        assert!(
            !merch_perms
                .iter()
                .any(|p| p.resource == forbidden.0 && p.action == forbidden.1),
            "caller_permissions must omit {}:{} for merchant tenant",
            forbidden.0,
            forbidden.1,
        );
    }
}
