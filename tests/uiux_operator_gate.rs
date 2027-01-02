//! Operator dashboard UI gate (2026-12-27; re-pointed at the framework
//! tree by F0, PR 327): the dashboard sources must carry the shared
//! SweepRoute design system and wire every built surface honestly.
//! Design input is not proof; the frontend CI proof
//! (qa/frontend-proof.mjs) checks the rendered page.
//!
//! F0 note: the vanilla web/ files this gate was written against are
//! retired by the framework scaffold. Each test below keeps its
//! invariant and asserts it against the framework sources (the single
//! token source, the shell layout, the navigation registry, the API
//! hooks). Assertions whose subject a later migration packet ports
//! are retired at the test they came from, with the owning packet
//! named — the same pattern as scripts/smoke_test.py (db53d1e).

use std::{
    fs,
    path::{Path, PathBuf},
};

fn read(rel: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|_| panic!("{rel} must exist"))
}

fn read_tree(dir: &Path, out: &mut String) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|_| panic!("{} must exist", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            read_tree(&path, out);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("ts" | "tsx" | "css" | "json" | "mjs")
        ) {
            out.push_str(&fs::read_to_string(&path).unwrap_or_default());
            out.push('\n');
        }
    }
}

/// The whole framework dashboard source tree: the HTML shell, every
/// file under web/src, and the web build scripts.
fn web() -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut out = read("web/index.html");
    read_tree(&root.join("web/src"), &mut out);
    read_tree(&root.join("web/scripts"), &mut out);
    out
}

#[test]
fn uiux_design_tokens_and_shell() {
    // The design identity is the sweeproute-frontend-design skill
    // palette, single-sourced in tokens.json (DESIGN rule 1) — the
    // gate asserts the skill values live in that one source.
    let tokens = read("web/src/theme/tokens.json").to_uppercase();
    for token in [
        "#EEF2F0", "#14201D", "#0E7C6B", "#C4622D", "#B8860B",
        "#D5DEDA", // light: paper, ink, rail teal, copper, gold, line
        "#101816", "#182420", "#EDF3F0", "#2FBFA5", "#E08A52", "#D9A441", "#2A3A34", // dark
    ] {
        assert!(
            tokens.contains(token),
            "tokens.json missing skill design token {token}"
        );
    }
    let all = web();
    for needle in [
        "Testnet",
        "Log out",
        "SplitRail",
        "Database healthy",
        "Cloud connected",
    ] {
        assert!(all.contains(needle), "dashboard missing {needle}");
    }
    // The shell parts exist as library components (DESIGN rule 3).
    read("web/src/layouts/dashboard-shell.tsx");
    read("web/src/components/shell/bottom-nav.tsx");
    read("web/src/components/shell/top-bar.tsx");
    let html = read("web/index.html");
    assert!(html.contains("data-theme"), "theme toggle wiring missing");
    assert!(
        html.contains("viewport-fit=cover"),
        "viewport-fit=cover missing, safe-area inset would stay zero"
    );
    let css = read("web/src/index.css");
    assert!(
        css.contains("overflow-x: hidden") || css.contains("overflow-x:hidden"),
        "390px no-overflow guard missing"
    );
    assert!(
        css.contains("prefers-reduced-motion"),
        "reduced motion missing"
    );
    assert!(css.contains(":focus-visible"), "visible focus missing");
    // Mobile bottom nav must never cover the last card (audit
    // 2026-12-27): the shell's main carries bottom clearance on
    // mobile, and the menu sheet pads for the device safe area.
    let shell = read("web/src/layouts/dashboard-shell.tsx");
    assert!(
        shell.contains("pb-24"),
        "mobile bottom clearance missing on shell main"
    );
    assert!(
        shell.contains("pb-safe"),
        "menu sheet safe-area padding missing"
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
    // F0 form of the wiring gate (skill rule: a built feature with no
    // menu entry is a defect; an entry with no page is labelled
    // planned, never faked). The router is built from the one
    // navigation registry, so every registered page is reachable; the
    // one entry whose feature is not built is labelled planned in the
    // registry itself. As packets F1-F5 port the pages, each adds its
    // API routes back to this test against web/src/lib/api/hooks.ts;
    // F5 restores the full route list.
    //
    // U0 form (story U0, PR 352): the gate follows the architecture.
    // U0 replaced the direct ALL_PAGES wiring with the one editions
    // registry (web/src/editions/): router.tsx consumes the selected
    // `edition` and builds its route table only from that edition's
    // active routes, the node edition's registry is itself derived
    // from ALL_PAGES in config/nav.ts, and planned entries live in
    // the registry as status 'planned' — never routed. The
    // assertions below pin those exact code lines (imports, filters
    // and the createBrowserRouter call), so the gate keeps its
    // original strength: one registry, every active entry routed,
    // no planned entry routed.
    //
    // C-1 fix form (PR 399): the gate follows the architecture
    // again, as it did for U0. The C-1 fix added the edition-derived
    // basename to the createBrowserRouter call as its second
    // argument — '/' on the node edition and '/admin' on the cloud
    // edition, whose Worker serves the console under that prefix —
    // so the pin below now covers the full multi-line call,
    // basename included, at the same exact-line strength as before.
    let router = read("web/src/router.tsx");
    assert!(
        router.contains("import { edition, type RouteEntry } from './editions';"),
        "router must be built from the editions registry"
    );
    assert!(
        router.contains(
            "const shellRoutes = edition.routes.filter((r) => r.layout === 'shell' && r.status === 'active');"
        ),
        "router must build its shell routes from the active routes of the one editions registry"
    );
    assert!(
        router.contains(
            ".filter((r) => r.layout === 'standalone' && r.status === 'active' && STANDALONE_PAGES[r.id])"
        ),
        "router must build its standalone routes from the active routes of the one editions registry"
    );
    assert!(
        router.contains(
            "createBrowserRouter([shellRoute, ...standaloneRoutes], {\n  basename: edition.basename,\n})"
        ),
        "router must be created from the edition-derived shell and standalone routes with the edition basename"
    );
    // The one registry the router consumes: editions/index.ts
    // selects exactly one edition config, by build configuration.
    let editions_index = read("web/src/editions/index.ts");
    assert!(
        editions_index.contains("export const edition: EditionConfig ="),
        "editions registry must export the one selected edition"
    );
    assert!(
        editions_index
            .contains("import.meta.env.VITE_EDITION === 'cloud' ? cloudEdition : nodeEdition"),
        "editions registry must select the cloud or node edition by build configuration"
    );
    // The node edition's registry is derived from the one navigation
    // registry — the transitive successor of the old direct
    // ALL_PAGES assertion: no node route exists outside nav.ts.
    let node_edition = read("web/src/editions/node.ts");
    assert!(
        node_edition.contains(
            "import { ALL_PAGES, BOTTOM_NAV_IDS, NAV_GROUPS, pageById } from '../config/nav';"
        ),
        "node edition registry must be derived from the navigation registry"
    );
    assert!(
        node_edition.contains("const shellRoutes: RouteEntry[] = ALL_PAGES.map((p) => ({"),
        "node edition shell routes must be mapped from ALL_PAGES"
    );
    // Navigation-closing form (packet NAV-CLOSE, PR 368): catalogue
    // joined ALL_PAGES in the Library group, so it now derives
    // through shellRoutes like every other shell page and the
    // hand-written catalogueRoute is gone; the pin follows the new
    // construction at the same strength — exactly the edition's
    // derived shell routes plus its standalone routes, nothing else.
    //
    // N3 fix-round form (audit D-A1, PR 375): the project detail
    // route was first written by hand in node.ts as a separate
    // projectDetailRoute entry, because the navigation registry did
    // not carry it; the fix round registers it in config/nav.ts as
    // a hidden non-nav page (NON_NAV_PAGES, still reached from a
    // Projects row at /projects/:id, never from the rail), so it
    // now derives through shellRoutes like every other shell page
    // and the hand-written entry is gone; the pin follows the new
    // construction at the same strength — exactly the edition's
    // derived shell routes plus its standalone routes, nothing else.
    assert!(
        node_edition.contains("routes: [...shellRoutes, ...standaloneRoutes],"),
        "node edition must register exactly its derived shell routes and its standalone routes"
    );
    // The registry's planned-entry mechanism: a planned route is a
    // first-class registry state, and — per the active-only filters
    // asserted above — it is never routed.
    let edition_types = read("web/src/editions/types.ts");
    assert!(
        edition_types.contains("export type RouteStatus = 'active' | 'planned' | 'excluded';"),
        "editions registry must carry planned and excluded as route statuses"
    );
    let cloud_edition = read("web/src/editions/cloud.ts");
    // Story C1 form: the operators screens are built, so the planned
    // operators entry is gone and the pin follows the new
    // construction at the same strength — the list, create and
    // detail routes are registered active under story C1 in the one
    // editions registry, with their titles read from the text module.
    assert!(
        cloud_edition.contains(
            "const operatorsRoute = entry(\n  'operators',\n  '/operators',\n  text.cloudOperators.list.title,"
        ) && cloud_edition.contains(
            "const operatorCreateRoute = entry(\n  'operator-create',\n  '/operators/new',\n  text.cloudOperators.create.form.title,"
        ) && cloud_edition.contains(
            "const operatorDetailRoute = entry(\n  'operator-detail',\n  '/operators/:id',\n  text.cloudOperators.detail.title,"
        ) && cloud_edition.contains("'active',\n  'C1',"),
        "built cloud operator screens must be registered as active in the editions registry"
    );
    // Story C4 form: deployments and policies are built too (PR
    // 387), so their registrations are pinned active in the same
    // single-line entry form, titles read from the text module.
    // No cloud screen remains planned; the planned-entry mechanism
    // itself stays pinned by the RouteStatus assert above.
    assert!(
        cloud_edition.contains(
            "entry('deployments', '/deployments', text.cloudDeployments.title, text.cloudDeployments.title, 'Platform', 'active', 'C4')"
        ) && cloud_edition.contains(
            "entry('policies', '/policies', text.cloudPolicies.title, text.cloudPolicies.title, 'Platform', 'active', 'C4')"
        ),
        "built cloud deployments and policies screens must be registered as active in the editions registry"
    );
    assert!(
        cloud_edition.contains("'active', 'U1', 'standalone')"),
        "the built cloud login must be registered active under story U1"
    );
    assert!(
        cloud_edition.contains("status: 'excluded',") && cloud_edition.contains("exclusion:"),
        "cloud screens its auth shape cannot serve must be registered excluded with the reason stated"
    );
    let nav = read("web/src/config/nav.ts");
    assert!(
        nav.contains("Merchant view (planned)"),
        "unbuilt merchant view must be labelled planned in the menu"
    );
    assert!(
        nav.contains("plannedReason:")
            && nav.contains(
                "DESIGN §2 D6: The merchant home is the common screens (overview, projects, invoices, wallet) resolving with merchant scope; a separate merchant-view screen would duplicate them."
            ),
        "merchant view must state its planned reason (DESIGN §2 D6) in the registry"
    );
    // The routes the scaffold itself wires: the shell's data hooks and
    // its log out call. Packet F1 adds the standalone auth family's
    // routes back here: the boot probe, first-run setup, sign in and
    // the one refresh exchange, all wired in web/src/lib/api/hooks.ts.
    // Packet F2 adds the Money Core routes the ported pages call:
    // payments (list + create), sweeps and their trigger, the watcher
    // status and the escrow rows, all in the same hooks module.
    // Packet F3 adds the Merchants and Projects routes: projects
    // (list + create), the per-project enable/disable actions and
    // the sweep-settings read and save, all in the same hooks
    // module. The merchant view stays unbuilt and planned (above):
    // F3 ports the operator-side pages only.
    // Packet F4 adds the Overview remainders, Connect and Admin
    // routes: alerts, backup status, the platform-collector audit
    // and veto, the API-key rotation, the webhook save, the webhook
    // deliveries and their retry, the user list and invite, and the
    // account security family (change password, two-factor setup,
    // verify and disable), all in the same hooks module.
    // Packet F5 completes the list with the off-ramp family: the
    // exchange connection read and save, the pending-change
    // approval pair, the contract-wallet balances, the conversion
    // jobs and the transfer record, all in the same hooks module.
    // With F5 every existing page is a real framework page and the
    // route list is full.
    let all = web();
    for route in [
        "/api/overview",
        "/health",
        "/api/cloud/status",
        "/api/auth/logout",
        "/api/auth/setup-status",
        "/api/auth/setup",
        "/api/auth/login",
        "/api/auth/refresh",
        "/api/payments",
        "/api/sweeps",
        "/api/sweeps/trigger",
        "/api/watcher/status",
        "/api/escrow",
        "/api/projects",
        "/sweep-settings",
        "/disable",
        "/enable",
        "/api/alerts",
        "/api/backup/status",
        "/api/platform-collector/audit",
        "/api/platform-collector/veto",
        "/api-key/rotate",
        "/webhook",
        "/api/webhooks/deliveries",
        "/retry",
        "/api/users",
        "/api/auth/change-password",
        "/api/auth/totp/setup",
        "/api/auth/totp/verify",
        "/api/auth/totp/disable",
        "/offramp/connection",
        "/approve-change",
        "/cancel-change",
        "/offramp/balances",
        "/offramp/jobs",
        "/transfer",
        "/api/checkout/",
        "/api/checkout/unified/",
        "/card-session",
        "/whop-session",
    ] {
        assert!(all.contains(route), "scaffold does not wire {route}");
    }
}

#[test]
fn uiux_backend_routes_exist() {
    // Routes live in the split route modules, not only src/api.rs.
    // Packet F4 extends the read set with the health-routes and
    // webhook modules and pins the backend half of its pages:
    // alerts, backup status, the collector audit and veto, the
    // webhook save and deliveries, the users list and the
    // two-factor family.
    // Packet F5 extends the read set with the off-ramp module and
    // pins the backend half of its pages: the balances, the
    // connection and its approval pair, the jobs and the transfer
    // record.
    // Packet E1 extends the read set with the unified checkout,
    // card on-ramp, and Whop gateway modules.
    // Packet N-O1 extends the read set with the checkout module:
    // the public checkout reads are registered through utoipa
    // there now, so their paths live in its `#[utoipa::path]`
    // annotations instead of `src/api.rs` route calls.
    let api = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        read("src/api.rs"),
        read("src/api/account.rs"),
        read("src/api/merchant.rs"),
        read("src/api/checkout.rs"),
        read("src/api/health_routes.rs"),
        read("src/api/webhook_config.rs"),
        read("src/api/offramp.rs"),
        read("src/api/unified_checkout.rs"),
        read("src/api/onramp_embed.rs"),
        read("src/api/whop_gateway.rs")
    );
    for route in [
        "/api/auth/change-password",
        "/api/projects/{id}/disable",
        "/api/projects/{id}/enable",
        "/api/projects/{id}/api-key/rotate",
        "/api/alerts",
        "/api/backup/status",
        "/api/platform-collector/audit",
        "/api/platform-collector/veto",
        "/api/projects/{id}/webhook",
        "/api/webhooks/deliveries",
        "/api/webhooks/deliveries/{id}/retry",
        "/api/users",
        "/api/auth/totp/setup",
        "/api/auth/totp/verify",
        "/api/auth/totp/disable",
        "/api/projects/{projectId}/offramp/balances",
        "/api/projects/{projectId}/offramp/connection",
        "/api/projects/{projectId}/offramp/connection/approve-change",
        "/api/projects/{projectId}/offramp/connection/cancel-change",
        "/api/projects/{projectId}/offramp/jobs",
        "/api/projects/{projectId}/offramp/jobs/{jobId}/transfer",
        "/api/checkout/{id}",
        "/api/checkout/{id}/qr.svg",
        "/api/checkout/unified/{id}",
        "/api/checkout/unified/{id}/qr.svg",
        "/api/checkout/unified/{id}/choose",
        "/api/checkout/unified/{id}/card-session",
        "/api/checkout/unified/{id}/whop-session",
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
    // The theme cookie mechanics live in the shell's theme hook and
    // the pre-paint script in main.tsx. The vanilla boot-sequence
    // needles ported with the setup and login pages in packet F1 and
    // are pinned here against the ported boot code: the boot gate
    // (web/src/components/shell/require-session.tsx) reads the
    // setup-status probe on first paint, follows its canRefresh flag
    // into the one refresh exchange, and the routes themselves are
    // pinned in uiux_every_built_route_is_wired above.
    for needle in ["sr-theme=", "document.cookie", "prefers-color-scheme: dark"] {
        assert!(all.contains(needle), "theme wiring missing {needle}");
    }
    assert!(
        all.contains("canRefresh"),
        "boot gate must follow the setup-status canRefresh flag"
    );
    read("web/src/components/shell/require-session.tsx");
    // The setup/login handlers live in the account module's auth
    // submodule since the account.rs split (U1 fix round); the pin
    // follows the handler to its new home, at the same strength.
    let account = read("src/api/account/auth.rs");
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
    // Mirrors scripts/smoke_test.py probe_checkout_ui_contract (PR196).
    // The backend half is unchanged by the frontend migration and
    // stays pinned here: the remaining amount comes from the API's
    // one calculation, and cancelled is a real checkout state.
    let api = read("src/api/checkout.rs");
    assert!(api.contains("remainingAmount") && api.contains("crate::qr::remaining_amount"));
    assert!(read("src/qr.rs").contains(r#""cancelled""#));
    // The closed-checkout disabling rules half of the vanilla-UI
    // contract is re-pinned here by packet E1 against the ported
    // public checkout page and helpers: non-payable invoices disable
    // the wallet/copy/QR controls and hide the QR, and expiry is
    // checked before allowing payment. The operator-form half was
    // re-pinned by packet F2.
    let checkout_page = read("web/src/pages/checkout-page.tsx");
    let checkout_lib = read("web/src/lib/checkout.ts");
    assert!(
        checkout_lib.contains("isPaymentPayable")
            && checkout_lib.contains("ALLOWLISTED_CHAIN_TOKENS"),
        "checkout safety gate must check payable status and allowlisted tokens"
    );
    assert!(
        checkout_page.contains("disabled={!payable}") && checkout_page.contains("SplitRail"),
        "checkout page must disable payable actions when closed and render SplitRail"
    );
    let create = read("web/src/pages/create-invoice-page.tsx");
    assert!(
        create.contains("name=\"baseAmount\"") && create.contains("inputMode=\"numeric\""),
        "invoice form must carry a required numeric baseAmount field"
    );
    assert!(
        create.contains("orderId, baseAmount"),
        "create submit must send the visible baseAmount value"
    );
    assert!(
        create.contains("BigInt(units) !== BigInt(baseAmount)"),
        "create submit must refuse when the amount boxes disagree"
    );
    let all = web();
    assert!(
        !all.contains("50000000") && !all.contains("Default Fee"),
        "no hard-coded default amount or fee label may return"
    );
    // The escrow warning needles from the vanilla contract return
    // with the F2 escrow port: the old-wallet warning is the safety
    // text of that page.
    for needle in ["OLD beneficiary wallet", "does NOT move escrow"] {
        assert!(all.contains(needle), "escrow safety missing {needle}");
    }
}
