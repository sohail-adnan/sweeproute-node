//! The declared-adapter table, split out of `effects.rs` for the
//! file line cap: every file allowed direct side-effect access, with
//! the exact effects allowed in it. The gate test enforces this
//! table; the manifest validator in `validate.rs` checks it against
//! every module manifest.

use super::Effect;

/// Every file allowed direct side-effect access, with the exact effects allowed in it. The gate test enforces this table.
#[must_use]
pub fn declared_adapters() -> &'static [(&'static str, &'static [Effect])] {
    use Effect::{Chain, Clock, Db, Env, Fs, Network, Process, Webhook};
    &[
        ("src/api/account.rs", &[Clock]),
        // The TOTP handlers split out of account.rs (U1 fix round);
        // their expiry check reads the clock directly, declared here.
        ("src/api/account/totp.rs", &[Clock]),
        ("src/api/checkout.rs", &[Clock]),
        ("src/api/dashboard.rs", &[Network, Chain]),
        // Merchant handlers touch no effect directly; the empty
        // list is the declaration, and the gate enforces it.
        ("src/api/merchant.rs", &[]),
        // Health handlers touch no effect directly either.
        ("src/api/health_routes.rs", &[Clock]),
        // Search handlers (story U3): DB reads through NodeDb,
        // including the webhook-deliveries read the index is
        // built from; the Tantivy index itself is in-memory.
        ("src/api/search_routes.rs", &[Db, Webhook]),
        ("src/api/session.rs", &[Env, Clock]),
        // FX quotes: HTTP fetch plus the fetched_at clock stamp;
        // the rate date itself comes from the payload.
        ("src/fx_quotes.rs", &[Network, Clock]),
        // The FX fetch handler builds its own short-lived HTTP client.
        ("src/api/fiat/rails.rs", &[Network]),
        // KHQR handlers: clock only, for the tag 99 creation
        // and expiry timestamps on dynamic codes; the boundary
        // module itself owns no clock.
        ("src/api/fiat/khqr_rails.rs", &[Clock]),
        // Europe pack handlers touch no effect directly; the
        // empty list is the declaration, and the gate enforces it.
        ("src/api/fiat/europe_rails.rs", &[]),
        // SPEI handlers touch no effect directly either.
        ("src/api/fiat/spei_rails.rs", &[]),
        // Egypt IPN handlers touch no effect directly either.
        ("src/api/fiat/egypt_rails.rs", &[]),
        // Gulf alias pack handlers touch no effect directly either.
        ("src/api/fiat/gulf_rails.rs", &[]),
        ("src/exchange_conversion.rs", &[Network]),
        ("src/exchange_conversion/wire.rs", &[Network]),
        // Central configuration: the one place the node reads its
        // environment; every other module uses the typed snapshot.
        ("src/config.rs", &[Env]),
        ("src/config/persist.rs", &[Fs]),
        ("src/api/sweep.rs", &[Network]),
        // Shopify handlers: network for token grants, clock for
        // ID-token expiry checks; stored expiry uses the DB clock.
        ("src/api/shopify.rs", &[Clock, Network]),
        (
            "src/api/rbac_tests/tests.rs",
            &[Clock, Db, Env, Fs, Network],
        ),
        ("src/api/webhook_config.rs", &[Webhook]),
        ("src/alerts.rs", &[Clock, Env]),
        ("src/api.rs", &[Webhook]),
        ("src/age_backup.rs", &[Clock, Fs, Env]),
        ("src/auth.rs", &[Clock]),
        ("src/backup.rs", &[Fs, Clock, Env]),
        ("src/cloud.rs", &[Network]),
        ("src/db/analytics.rs", &[Db]),
        ("src/db/ledger.rs", &[Db, Webhook]),
        ("src/db/memberships.rs", &[Db]),
        ("src/db/payouts.rs", &[Db]),
        ("src/db/projects.rs", &[Db]),
        ("src/db/rbac.rs", &[Db]),
        ("src/rbac/adapter.rs", &[Db]),
        ("src/db/records.rs", &[Db, Webhook]),
        ("src/db/sweeps/settings.rs", &[Db]),
        ("src/db/sweeps.rs", &[Clock, Db, Webhook]),
        ("src/db/shopify.rs", &[Db]),
        ("src/db/fiat.rs", &[Db]),
        ("src/db/offramp.rs", &[Db, Clock]),
        ("src/offramp/chain.rs", &[Network, Chain]),
        ("src/api/offramp.rs", &[Network, Clock]),
        ("src/api/offramp_connection.rs", &[Clock]),
        // On-ramp persistence: DB only; the checkout close and
        // its webhook stay inside the unified close path.
        ("src/db/onramp.rs", &[Db]),
        // On-ramp handlers: DB via NodeDb, clock for the widget
        // expiry check; provider calls stay in the adapter.
        ("src/api/onramp_embed.rs", &[Db, Clock]),
        // The Transak adapter: outbound HTTPS plus the widget
        // expiry stamp.
        ("src/onramp_embed/transak.rs", &[Network, Clock]),
        // The on-ramp boundary itself: it constructs the
        // provider client (like exchange_conversion.rs).
        ("src/onramp_embed.rs", &[Network]),
        // Blacklist monitor: the worker reads the chain only
        // through rpc.rs (Network + the chain call shapes) on
        // its interval clock; its DB layer is DB only; the
        // routes touch no effect directly.
        ("src/blacklist_monitor.rs", &[Clock, Network, Chain]),
        ("src/db/blacklist.rs", &[Db]),
        ("src/api/blacklist.rs", &[]),
        // Whop fiat gateway: the boundary and its wire client
        // call the provider over the network (the client also
        // reads the clock for its request timestamps); the DB
        // layer is DB only; the routes read the clock for the
        // webhook timestamp tolerance; the apply half is DB
        // only. The payout half (C44) is DB only on both sides:
        // the watcher hook records receipts through the DB
        // layer, and the payout routes read them back.
        // `verify.rs` is pure (time is a parameter) and needs
        // no entry.
        ("src/whop_gateway.rs", &[Network]),
        ("src/whop_gateway/whop_api.rs", &[Network, Clock]),
        ("src/whop_gateway/payout.rs", &[Db]),
        ("src/db/whop.rs", &[Db]),
        ("src/api/whop_gateway.rs", &[Db, Clock]),
        ("src/api/whop_gateway/apply.rs", &[Db]),
        ("src/api/whop_gateway/payout.rs", &[Db]),
        ("src/api/creation_queue.rs", &[Clock]),
        // Funded-proof live drivers (ignored tests only, never
        // run in CI): the chains-bitcoin driver reads its
        // descriptors from the shell environment and polls on
        // the tokio clock; the chains-solana driver reads its
        // signer file path from the shell environment and polls
        // on the clock. The production code in both files
        // touches no effect directly; the declarations cover
        // the test code, which the gate scans with the file.
        ("src/chains_bitcoin.rs", &[Env, Clock]),
        ("src/chains_solana.rs", &[Env, Clock]),
        ("src/db/gmail.rs", &[Db]),
        // Gmail handlers: DB only; Google calls stay in the adapters.
        ("src/api/fiat/gmail_rails.rs", &[Db]),
        ("src/fiat_gmail/oauth.rs", &[Network]),
        ("src/fiat_gmail/client.rs", &[Network]),
        ("src/fiat_gmail/poller.rs", &[Clock, Db, Network]),
        ("src/db/email_outbox.rs", &[Db]),
        ("src/email_outbox.rs", &[Network]),
        ("src/db/unified_checkout.rs", &[Db, Webhook]),
        ("src/api/unified_checkout.rs", &[Db]),
        ("src/api/wallet_registry.rs", &[Clock]),
        ("src/db/wallet_registry.rs", &[Db]),
        ("src/fee_sweep_wiring.rs", &[Clock]),
        ("src/fee_terms.rs", &[]),
        ("src/api/fiat/upi_rails.rs", &[Db]),
        ("src/db/users.rs", &[Clock, Db]),
        ("src/db/webhook_secrets.rs", &[Db]),
        ("src/db/webhooks.rs", &[Db, Webhook]),
        ("src/db.rs", &[Clock, Db, Webhook]),
        ("src/escrow.rs", &[Network, Chain]),
        ("src/integrity.rs", &[Clock, Network, Chain]),
        ("src/jobs.rs", &[Db]),
        ("src/main.rs", &[Env, Network, Process, Fs]),
        ("src/qr.rs", &[Clock]),
        ("src/rpc.rs", &[Network, Chain, Env]),
        ("src/secrets.rs", &[Fs, Env, Process, Clock]),
        // Age secret tool (split out of main.rs): reads the
        // crate version from the build env; file access stays
        // inside the secrets/age-backup adapters it calls.
        ("src/secret_tools.rs", &[Env]),
        ("src/secrets/backup.rs", &[Env, Fs]),
        ("src/secrets/bulk.rs", &[Fs]),
        ("src/ssrf.rs", &[Env]),
        (
            "src/signed_config/mod.rs",
            &[Fs, Env, Clock, Network, Process],
        ),
        // Wire conversion lives in sweeproute-core (pure, no node file).
        ("src/signed_config/collector.rs", &[Env, Fs, Process]),
        // Credential-health reporting (C47): one outbound POST per
        // report through the caller's client; the fs/env/process
        // patterns are its inline tests' temp secret directory.
        (
            "src/signed_config/credential_health.rs",
            &[Network, Fs, Env, Process],
        ),
        ("src/signed_config/sync.rs", &[]),
        ("src/sweeper.rs", &[Env, Clock, Network, Chain]),
        (
            "src/sweeper/reconcile.rs",
            &[Env, Network, Chain, Db, Webhook],
        ),
        // Relayer submission: one outbound POST through the caller's
        // client; every input arrives as a parameter.
        ("src/sweeper/relayer.rs", &[Network]),
        ("src/watcher.rs", &[Env, Clock, Network, Chain]),
        ("src/webhooks.rs", &[Env, Clock, Network, Db, Webhook]),
        ("src/cache.rs", &[Effect::Fs]),
        // Governor eviction tick (clock); peer SocketAddr in tests.
        ("src/ratelimit.rs", &[Clock, Network]),
        // Observability (default-off feature): config reads env once at
        // startup; the collector tick is a clock effect. Exporters and
        // metrics touch no effect directly (in-memory registry only).
        ("src/observability/mod.rs", &[Env, Clock]),
        ("src/observability/exporters.rs", &[]),
        ("src/observability/metrics.rs", &[]),
        ("src/api/metrics_routes.rs", &[Clock]),
        // OpenBao provider (default-off feature): config from env,
        // worker thread is a process effect, SDK client is network.
        ("src/openbao.rs", &[Env, Network, Process]),
        ("src/analytics.rs", &[Db, Clock, Fs]),
        // The Polars totals engine is pure compute; the Fs entry is
        // only its wiring-guard test reading its own source at
        // compile time, the same over-declaration analytics.rs makes.
        ("src/analytics_engine.rs", &[Fs]),
        ("src/foundation_payouts.rs", &[]),
        ("src/api/foundation_payouts.rs", &[Clock]),
        ("src/remote_patch.rs", &[]),
        ("src/api/remote_patch.rs", &[Db]),
    ]
}
