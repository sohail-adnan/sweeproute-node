//! Operator dashboard UI gate (2026-12-27): the built page must carry the
//! shared SweepRoute design system and wire every built API route.
//! Design input is not proof; Playwright checks the rendered page.

use std::{fs, path::PathBuf};

fn read(rel: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|_| panic!("{rel} must exist"))
}

fn web() -> String {
    format!(
        "{}\n{}\n{}\n{}",
        read("web/index.html"),
        read("web/style.css"),
        read("web/app.js"),
        read("web/escrow.js")
    )
}

#[test]
fn uiux_design_tokens_and_shell() {
    let css = read("web/style.css");
    for token in [
        "#F4F6FA", "#101C2E", "#175CD3", "#7186A3", "#6941C6", "#DCE3ED", // light
        "#0A111F", "#121D31", "#E9F0FA", "#2B6BDE", "#8499B8", "#A48CF2", "#263650", // dark
    ] {
        assert!(
            css.to_uppercase().contains(&token.to_uppercase()),
            "style.css missing design token {token}"
        );
    }
    let html = read("web/index.html");
    for needle in [
        "Testnet",
        "Log out",
        "bottom-nav",
        "menu-sheet",
        "left-rail",
        "split-rail",
        "Database healthy",
        "Cloud connected",
    ] {
        assert!(web().contains(needle), "dashboard missing {needle}");
    }
    assert!(html.contains("data-theme"), "theme toggle wiring missing");
    assert!(
        css.contains("overflow-x:hidden") || css.contains("overflow-x: hidden"),
        "390px no-overflow guard missing"
    );
    assert!(
        css.contains("prefers-reduced-motion"),
        "reduced motion missing"
    );
    assert!(css.contains(":focus-visible"), "visible focus missing");
    // Mobile bottom nav must never cover the last card (audit 2026-12-27):
    // same clearance as cloud admin, plus the device safe area.
    for needle in [
        "scroll-padding-bottom:calc(112px + env(safe-area-inset-bottom,0px))",
        ".main { padding:14px 12px calc(112px + env(safe-area-inset-bottom,0px)); }",
        ".auth-wrap { padding-bottom:calc(112px + env(safe-area-inset-bottom,0px)); }",
        ".menu-sheet { padding-bottom:calc(16px + env(safe-area-inset-bottom,0px)); }",
    ] {
        assert!(
            css.contains(needle),
            "mobile bottom clearance missing {needle}"
        );
    }
    assert!(
        html.contains("viewport-fit=cover"),
        "viewport-fit=cover missing, safe-area inset would stay zero"
    );
}

#[test]
fn uiux_plain_english_health_never_raw_codes() {
    let all = web();
    for banned in ["Cloud: —", "PG:", ">—<", "Sign out"] {
        assert!(!all.contains(banned), "dashboard still shows {banned:?}");
    }
}

#[test]
fn uiux_every_built_route_is_wired() {
    let js = format!("{}\n{}", read("web/app.js"), read("web/escrow.js"));
    for route in [
        "/health",
        "/api/auth/setup-status",
        "/api/auth/setup",
        "/api/auth/login",
        "/api/auth/logout",
        "/api/auth/refresh",
        "/api/auth/totp/setup",
        "/api/auth/totp/verify",
        "/api/auth/totp/disable",
        "/api/auth/change-password",
        "/api/users",
        "/api/projects",
        "/disable",
        "/enable",
        "/api-key/rotate",
        "/api/cloud/status",
        "/api/platform-collector/veto",
        "/api/platform-collector/audit",
        "/api/watcher/status",
        "/api/overview",
        "/api/escrow",
        "/webhook",
        "/api/webhooks/deliveries",
        "/retry",
        "/sweep-settings",
        "/api/sweeps",
        "/api/sweeps/trigger",
        "/submitted",
        "/confirmed",
        "/requeue",
        "/api/payments",
        "/api/checkout/",
        "/qr.svg",
        "/api/backup/status",
        "/api/alerts",
    ] {
        assert!(js.contains(route), "app.js does not wire {route}");
    }
    // Merchant invoice API is documented for merchants, not called by the
    // operator session; it must be named honestly on the Connect screen.
    assert!(
        js.contains("/api/v1/invoices"),
        "merchant API not documented"
    );
}

#[test]
fn uiux_backend_routes_exist() {
    // Routes live in the split route modules, not only src/api.rs.
    let api = format!(
        "{}\n{}\n{}",
        read("src/api.rs"),
        read("src/api/account.rs"),
        read("src/api/merchant.rs")
    );
    for route in [
        "/api/auth/change-password",
        "/api/projects/{id}/disable",
        "/api/projects/{id}/enable",
        "/api/projects/{id}/api-key/rotate",
    ] {
        assert!(
            api.contains(route),
            "api route modules missing route {route}"
        );
    }
    let migration = read("migrations/0013_project_disabled.sql");
    assert!(migration.contains("disabled_at"), "disable column missing");
}

#[test]
fn uiux_merchant_isolation_gap_is_honest() {
    let all = web();
    assert!(
        all.contains("planned") && all.to_lowercase().contains("isolation"),
        "merchant view must state the isolation gap, never fake it"
    );
}

#[test]
fn uiux_no_web_storage() {
    // CI ci_session_storage_probe: no browser web storage anywhere in
    // web/. Theme is a plain non-sensitive cookie plus the system
    // colour scheme; signed-in state and the current user come from
    // the authenticated overview call (session cookie), in memory only.
    let all = web();
    for banned in ["localStorage", "sessionStorage"] {
        assert!(!all.contains(banned), "web/ must not use {banned}");
    }
    let js = read("web/app.js");
    for needle in [
        "prefers-color-scheme: dark",
        "sr-theme=",
        "document.cookie",
        "const s = await api(\"/api/auth/setup-status\");",
        "enterDashboard(s.user)",
        "post(\"/api/auth/refresh\")",
    ] {
        assert!(js.contains(needle), "app.js missing {needle}");
    }
    let account = read("src/api/account.rs");
    assert!(
        account.contains("\"canRefresh\": can_refresh"),
        "setup-status must report the session-derived boot state"
    );
    let dashboard = read("src/api/dashboard.rs");
    assert!(
        dashboard.contains("\"user\": { \"id\": claims.user_id"),
        "overview must return the session user for the dashboard shell"
    );
}

#[test]
fn uiux_checkout_safety_contract() {
    // Mirrors scripts/smoke_test.py probe_checkout_ui_contract (PR196):
    // the identical UI must keep the old checkout safety behaviour, not
    // just look the same. String checks here are the fast gate; the
    // Playwright proof exercises the rendered states.
    let html = read("web/index.html");
    let js = read("web/app.js");
    let all = web();
    assert!(
        html.contains(r#"name="baseAmount" required inputmode="numeric""#),
        "invoice form must carry a required numeric baseAmount field"
    );
    assert!(
        js.contains("create-invoice-template") && js.contains("baseAmount: fd.baseAmount"),
        "dashboard must clone the static invoice form and submit its visible baseAmount"
    );
    assert!(!html.contains(r#"value="50000000""#) && !html.contains("Default Fee"));
    assert!(
        !js.contains("computeRemainingAmount"),
        "remaining must come from the API"
    );
    for needle in [
        "payment.remainingAmount",
        r#"if (!["pending", "scanning", "confirming", "detected"].includes(st)) return false;"#,
        r#"if (["pending", "scanning", "confirming", "detected"].includes(st)) {"#,
        "walletBtn.disabled = true",
        "copyBtn.disabled = true",
        "addrBtn.disabled = true",
        "uriBtn.disabled = true",
        "Invoice expiry is unavailable",
        r#"disableClosedCheckout("Invoice expired. Do not send funds.")"#,
        "latestPayment.remainingAmount !== payment.remainingAmount",
        "encodeErc20Transfer(latestPayment.depositAddress, latestPayment.remainingAmount)",
        r#""Unavailable""#,
        "OLD beneficiary wallet",
        "does NOT move escrow",
    ] {
        assert!(all.contains(needle), "checkout safety missing {needle}");
    }
    for banned in [r#"payment.tokenSymbol || "USDC""#, "tokenDecimals ||"] {
        assert!(!js.contains(banned), "checkout must not guess {banned}");
    }
    let api = read("src/api/checkout.rs");
    assert!(api.contains("remainingAmount") && api.contains("crate::qr::remaining_amount"));
    assert!(read("src/qr.rs").contains(r#""cancelled""#));
}
