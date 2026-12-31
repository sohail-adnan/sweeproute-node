//! Module needs/failures manifest and declared adapters. Split out of `lib.rs` for the line cap; re-exported from the crate root.

use super::{Module, ModuleSet};

/// A side effect a module may need. Declaring it here is the only way direct
/// access is allowed, and only in a declared adapter file (see [`declared_adapters`]): no hidden effects, failures up front.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effect {
    Db,
    Chain,
    Clock,
    Network,
    Fs,
    Webhook,
    Env,
    Process,
}

impl Effect {
    pub const ALL: [Self; 8] = [
        Self::Db,
        Self::Chain,
        Self::Clock,
        Self::Network,
        Self::Fs,
        Self::Webhook,
        Self::Env,
        Self::Process,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Db => "db",
            Self::Chain => "chain",
            Self::Clock => "clock",
            Self::Network => "network",
            Self::Fs => "fs",
            Self::Webhook => "webhook",
            Self::Env => "env",
            Self::Process => "process",
        }
    }

    /// The failure a module must declare for needing this effect.
    #[must_use]
    pub const fn failure(self) -> FailureKind {
        match self {
            Self::Db => FailureKind::DbUnavailable,
            Self::Chain => FailureKind::ChainUnavailable,
            Self::Clock => FailureKind::ClockUnavailable,
            Self::Network => FailureKind::NetworkUnavailable,
            Self::Fs => FailureKind::FsUnavailable,
            Self::Webhook => FailureKind::WebhookDeliveryFailed,
            Self::Env => FailureKind::ConfigInvalid,
            Self::Process => FailureKind::ProcessUnavailable,
        }
    }
}

/// A failure a module can return. Every module declares its set in
/// its manifest, so callers know the failure surface before wiring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FailureKind {
    InvalidInput,
    Unauthorized,
    Conflict,
    ConfigInvalid,
    DbUnavailable,
    ChainUnavailable,
    ClockUnavailable,
    NetworkUnavailable,
    FsUnavailable,
    WebhookDeliveryFailed,
    ProcessUnavailable,
}

impl FailureKind {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::InvalidInput => "invalid-input",
            Self::Unauthorized => "unauthorized",
            Self::Conflict => "conflict",
            Self::ConfigInvalid => "config-invalid",
            Self::DbUnavailable => "db-unavailable",
            Self::ChainUnavailable => "chain-unavailable",
            Self::ClockUnavailable => "clock-unavailable",
            Self::NetworkUnavailable => "network-unavailable",
            Self::FsUnavailable => "fs-unavailable",
            Self::WebhookDeliveryFailed => "webhook-delivery-failed",
            Self::ProcessUnavailable => "process-unavailable",
        }
    }
}

/// One module's declaration: what it needs, how it can fail, and the
/// adapter files allowed to touch those effects directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleManifest {
    pub module: Module,
    pub needs: &'static [Effect],
    /// Needs reached only through another declared adapter (for
    /// example the shared database layer), never directly. Coverage
    /// is exact: an uncovered need fails validation.
    pub indirect: &'static [Effect],
    pub failures: &'static [FailureKind],
    pub adapters: &'static [&'static str],
}

impl Module {
    #[must_use]
    pub const fn manifest(self) -> ModuleManifest {
        use Effect::{Chain, Clock, Db, Env, Fs, Network, Process, Webhook};
        use FailureKind::{
            ChainUnavailable, ClockUnavailable, ConfigInvalid, Conflict, DbUnavailable,
            FsUnavailable, InvalidInput, NetworkUnavailable, ProcessUnavailable, Unauthorized,
            WebhookDeliveryFailed,
        };
        match self {
            Self::MerchantApi => ModuleManifest {
                module: self,
                needs: &[Db, Clock],
                indirect: &[Db, Clock],
                failures: &[InvalidInput, Unauthorized, DbUnavailable, ClockUnavailable],
                adapters: &["src/api/merchant.rs"],
            },
            Self::Invoice => ModuleManifest {
                module: self,
                needs: &[Db, Clock, Chain, Webhook],
                indirect: &[Db, Chain, Webhook],
                failures: &[
                    InvalidInput,
                    Conflict,
                    DbUnavailable,
                    ClockUnavailable,
                    ChainUnavailable,
                    WebhookDeliveryFailed,
                ],
                adapters: &["src/api/checkout.rs", "src/qr.rs"],
            },
            Self::Watcher => ModuleManifest {
                module: self,
                needs: &[Db, Chain, Clock, Network, Env],
                indirect: &[Db],
                failures: &[
                    ConfigInvalid,
                    DbUnavailable,
                    ChainUnavailable,
                    ClockUnavailable,
                    NetworkUnavailable,
                ],
                adapters: &["src/watcher.rs", "src/rpc.rs"],
            },
            Self::Sweeper => ModuleManifest {
                module: self,
                needs: &[Db, Chain, Clock, Network, Env, Webhook],
                indirect: &[],
                failures: &[
                    InvalidInput,
                    Conflict,
                    ConfigInvalid,
                    DbUnavailable,
                    ChainUnavailable,
                    ClockUnavailable,
                    NetworkUnavailable,
                    WebhookDeliveryFailed,
                ],
                adapters: &[
                    "src/sweeper.rs",
                    "src/sweeper/reconcile.rs",
                    "src/sweeper/relayer.rs",
                    "src/api/sweep.rs",
                    "src/db/sweeps/settings.rs",
                    "src/db/sweeps.rs",
                ],
            },
            Self::Webhook => ModuleManifest {
                module: self,
                needs: &[Db, Clock, Network, Env, Webhook, Fs],
                indirect: &[Fs],
                failures: &[
                    InvalidInput,
                    ConfigInvalid,
                    DbUnavailable,
                    ClockUnavailable,
                    NetworkUnavailable,
                    WebhookDeliveryFailed,
                    FsUnavailable,
                ],
                adapters: &[
                    "src/webhooks.rs",
                    "src/api/webhook_config.rs",
                    "src/db/webhooks.rs",
                    "src/db/webhook_secrets.rs",
                ],
            },
            Self::Dashboard => ModuleManifest {
                module: self,
                needs: &[Db, Clock, Network, Chain],
                indirect: &[Db, Clock],
                failures: &[
                    Unauthorized,
                    DbUnavailable,
                    ClockUnavailable,
                    NetworkUnavailable,
                    ChainUnavailable,
                ],
                adapters: &["src/api/dashboard.rs"],
            },
            Self::Escrow => ModuleManifest {
                module: self,
                needs: &[Db, Chain, Network, Clock],
                indirect: &[Db, Clock],
                failures: &[
                    InvalidInput,
                    Conflict,
                    DbUnavailable,
                    ChainUnavailable,
                    NetworkUnavailable,
                    ClockUnavailable,
                ],
                adapters: &["src/escrow.rs"],
            },
            Self::Backup => ModuleManifest {
                module: self,
                needs: &[Db, Fs, Clock, Env, Process],
                indirect: &[Db],
                failures: &[
                    ConfigInvalid,
                    DbUnavailable,
                    FsUnavailable,
                    ClockUnavailable,
                    ProcessUnavailable,
                ],
                adapters: &[
                    "src/backup.rs",
                    "src/secrets.rs",
                    "src/secrets/backup.rs",
                    "src/secrets/bulk.rs",
                    "src/age_backup.rs",
                ],
            },
            Self::Alerts => ModuleManifest {
                module: self,
                needs: &[Clock, Env],
                indirect: &[],
                failures: &[ConfigInvalid, ClockUnavailable],
                adapters: &["src/alerts.rs"],
            },
            Self::ConfigSync => ModuleManifest {
                module: self,
                // Signed-config sync (C29) is part of config-sync:
                // it reads the pin from env, fetches over network,
                // caches the last verified config on fs, and its
                // temp-file name uses the process id.
                needs: &[Db, Network, Clock, Env, Fs, Process],
                indirect: &[Db],
                failures: &[
                    ConfigInvalid,
                    DbUnavailable,
                    NetworkUnavailable,
                    ClockUnavailable,
                    FsUnavailable,
                    ProcessUnavailable,
                ],
                adapters: &[
                    "src/cloud.rs",
                    "src/signed_config/mod.rs",
                    "src/signed_config/collector.rs",
                    "src/signed_config/sync.rs",
                ],
            },
            Self::Analytics => ModuleManifest {
                module: self,
                // Read-only funnel aggregates over the operator
                // database; the clock only bounds the period.
                needs: &[Db, Clock, Fs],
                indirect: &[],
                failures: &[DbUnavailable, ClockUnavailable, FsUnavailable],
                adapters: &["src/analytics.rs", "src/db/analytics.rs"],
            },
            Self::Payouts => ModuleManifest {
                module: self,
                // Payout records reach the database and the clock only through
                // shared adapters; payout files touch no effect directly.
                needs: &[Db, Clock],
                indirect: &[Db],
                failures: &[
                    InvalidInput,
                    Unauthorized,
                    Conflict,
                    DbUnavailable,
                    ClockUnavailable,
                ],
                adapters: &["src/foundation_payouts.rs", "src/api/foundation_payouts.rs"],
            },
            Self::RemotePatch => ModuleManifest {
                module: self,
                // Patch records reach the database and the clock only through
                // shared adapters; patch files touch no effect directly.
                needs: &[Db],
                indirect: &[],
                failures: &[InvalidInput, Unauthorized, Conflict, DbUnavailable],
                adapters: &["src/remote_patch.rs", "src/api/remote_patch.rs"],
            },
            Self::Jobs => ModuleManifest {
                module: self,
                // Apalis queue storage and the job body both use the
                // operator Postgres database; nothing else.
                needs: &[Db],
                indirect: &[],
                failures: &[DbUnavailable],
                adapters: &["src/jobs.rs"],
            },
        }
    }

    #[must_use]
    pub const fn needs(self) -> &'static [Effect] {
        self.manifest().needs
    }

    #[must_use]
    pub const fn failures(self) -> &'static [FailureKind] {
        self.manifest().failures
    }
}

/// Core (non-module) adapter files: startup, auth, the shared database
/// layer and secret store. They are declared here so their direct effects are visible in the same place as module effects.
pub const CORE_ADAPTERS: &[&str] = &[
    "src/main.rs",
    "src/config.rs",
    "src/config/persist.rs",
    "src/api.rs",
    "src/api/account.rs",
    "src/api/account/totp.rs",
    "src/api/health_routes.rs",
    "src/api/session.rs",
    "src/api/rbac_tests/tests.rs",
    "src/auth.rs",
    "src/db.rs",
    "src/db/analytics.rs",
    "src/db/ledger.rs",
    "src/db/memberships.rs",
    "src/db/payouts.rs",
    "src/db/projects.rs",
    "src/db/rbac.rs",
    "src/rbac/adapter.rs",
    "src/db/records.rs",
    "src/db/users.rs",
    "src/integrity.rs",
    "src/secrets.rs",
    "src/secret_tools.rs",
    "src/secrets/backup.rs",
    "src/secrets/bulk.rs",
    "src/ssrf.rs",
    "src/cache.rs",
    "src/ratelimit.rs",
    "src/observability/mod.rs",
    "src/observability/exporters.rs",
    "src/observability/metrics.rs",
    "src/api/metrics_routes.rs",
    "src/openbao.rs",
    "src/analytics.rs",
    // Shopify product integration (feature `shopify`): shared
    // database layer plus the node's declared shop client.
    "src/db/shopify.rs",
    "src/api/shopify.rs",
    // Native fiat rails (feature `fiat`): shared database layer.
    "src/db/fiat.rs",
    "src/api/fiat/upi_rails.rs",
    // KHQR rail (feature `fiat`): clock for tag 99 timestamps.
    "src/api/fiat/khqr_rails.rs",
    // Europe pack handlers (feature `fiat`): no direct effects;
    // the builders are pure and time-free.
    "src/api/fiat/europe_rails.rs",
    // SPEI handlers (feature `fiat`): no direct effects; the
    // instruction builder is pure.
    "src/api/fiat/spei_rails.rs",
    // Egypt IPN handlers (feature `fiat`): no direct effects.
    "src/api/fiat/egypt_rails.rs",
    // Gulf alias pack handlers (feature `fiat`): no direct effects.
    "src/api/fiat/gulf_rails.rs",
    // Gmail bank-alert channel (feature `fiat-gmail`).
    "src/db/gmail.rs",
    "src/api/fiat/gmail_rails.rs",
    "src/fiat_gmail/oauth.rs",
    "src/fiat_gmail/client.rs",
    "src/fiat_gmail/poller.rs",
    // Email outbox (feature `email-outbox`): shared database
    // layer plus the node's declared SMTP client.
    "src/db/email_outbox.rs",
    "src/email_outbox.rs",
    // Unified checkout (feature `fiat`): close-once table and public checkout handlers.
    "src/db/unified_checkout.rs",
    "src/api/unified_checkout.rs",
    // Wallet-registry wiring (`fiat` + `wallet-registry`): registry routes, fee-pull wiring.
    "src/api/wallet_registry.rs",
    // Wallet-registry persistence (`fiat` + `wallet-registry`):
    // the registry's database layer and its blocking persist
    // bridge (migration 0032).
    "src/db/wallet_registry.rs",
    // Fee auto-sweep wiring (`fiat` + `wallet-registry`): the
    // accrual caller and the tick loop (C46); the tick's
    // interval is its one declared effect.
    "src/fee_sweep_wiring.rs",
    // Fee terms (no feature gate): the one SplitRequest
    // construction shared by the batch builder and the C46
    // accrual; pure shared-core quoting, no effects.
    "src/fee_terms.rs",
    // FX quotes (`fiat`): declared ECB/Frankfurter clients.
    "src/fx_quotes.rs",
    "src/api/fiat/rails.rs",
    "src/exchange_conversion.rs",      // exchange conversion (fiat)
    "src/exchange_conversion/wire.rs", // exchange conversion wire impl (fiat)
    // Merchant off-ramp (feature `offramp`): jobs + connections.
    "src/db/offramp.rs",
    "src/offramp/chain.rs",
    "src/api/offramp.rs",
    "src/api/offramp_connection.rs",
    // Embedded card on-ramp (feature `onramp-embed`): session
    // persistence, checkout handlers and the provider adapter.
    "src/db/onramp.rs",
    "src/api/onramp_embed.rs",
    "src/onramp_embed.rs",
    "src/onramp_embed/transak.rs",
    // Issuer blacklist monitoring (feature `blacklist-monitor`):
    // the monitor worker, its database layer and its routes.
    "src/blacklist_monitor.rs",
    "src/db/blacklist.rs",
    "src/api/blacklist.rs",
    // Whop fiat gateway (feature `fiat-whop`): the provider
    // boundary, its wire client, its database layer and its
    // routes (the webhook apply half included), plus the
    // payout-target half (C44): the watcher receipt hook and
    // the payout routes.
    "src/whop_gateway.rs",
    "src/whop_gateway/whop_api.rs",
    "src/whop_gateway/payout.rs",
    "src/db/whop.rs",
    "src/api/whop_gateway.rs",
    "src/api/whop_gateway/apply.rs",
    "src/api/whop_gateway/payout.rs",
    // Invoice-creation waiting queue (C43): the queue reads the
    // wall clock for the limiter's caller-supplied `now` and
    // sleeps on the tokio clock between window checks.
    "src/api/creation_queue.rs",
    // Chain boundaries (features `chains-bitcoin` /
    // `chains-solana`): the production boundaries touch no
    // effect directly; the declarations exist for the ignored
    // funded-proof live drivers in their test modules.
    "src/chains_bitcoin.rs",
    "src/chains_solana.rs",
];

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
        ("src/foundation_payouts.rs", &[]),
        ("src/api/foundation_payouts.rs", &[Clock]),
        ("src/remote_patch.rs", &[]),
        ("src/api/remote_patch.rs", &[Db]),
    ]
}

mod validate;
pub use validate::validate_manifests;

impl ModuleSet {
    /// Union of effects the enabled modules declare they need, in
    /// registry order. A minimal set needs nothing.
    #[must_use]
    pub fn required_effects(self) -> Vec<Effect> {
        Effect::ALL
            .into_iter()
            .filter(|effect| {
                Module::ALL
                    .into_iter()
                    .any(|m| self.is_enabled(m) && m.needs().contains(effect))
            })
            .collect()
    }
}

/// Clock port. Production adapters read the system clock; tests use
/// [`FakeClock`] so time never hides inside a unit under test.
pub trait Clock {
    fn now_unix(&self) -> i64;
}

/// Deterministic clock double.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FakeClock {
    now_unix: i64,
}

impl FakeClock {
    #[must_use]
    pub const fn new(now_unix: i64) -> Self {
        Self { now_unix }
    }

    pub fn advance(&mut self, secs: i64) {
        self.now_unix += secs;
    }
}

impl Clock for FakeClock {
    fn now_unix(&self) -> i64 {
        self.now_unix
    }
}

/// Webhook delivery port. The real adapter is the webhook worker;
/// tests use [`RecordingWebhook`].
pub trait WebhookSink {
    /// # Errors
    /// Returns [`FailureKind::WebhookDeliveryFailed`] when the
    /// delivery cannot be accepted.
    fn deliver(&mut self, event: &str, payload: &[u8]) -> Result<(), FailureKind>;
}

/// Recording webhook double; [`RecordingWebhook::failing`] models a
/// receiver that always rejects.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RecordingWebhook {
    pub deliveries: Vec<(String, Vec<u8>)>,
    fail: bool,
}

impl RecordingWebhook {
    #[must_use]
    pub fn failing() -> Self {
        Self {
            deliveries: Vec::new(),
            fail: true,
        }
    }
}

impl WebhookSink for RecordingWebhook {
    fn deliver(&mut self, event: &str, payload: &[u8]) -> Result<(), FailureKind> {
        if self.fail {
            return Err(FailureKind::WebhookDeliveryFailed);
        }
        self.deliveries.push((event.to_string(), payload.to_vec()));
        Ok(())
    }
}

/// Chain read port. The real adapter is the RPC client; tests use
/// [`FakeChain`]. Reads only: this port cannot move money.
pub trait ChainReader {
    /// # Errors
    /// Returns [`FailureKind::ChainUnavailable`] for an unknown or
    /// unreachable chain.
    fn block_number(&self, chain_id: u64) -> Result<u64, FailureKind>;

    /// # Errors
    /// Returns [`FailureKind::ChainUnavailable`] for an unknown or
    /// unreachable chain.
    fn balance_wei(&self, chain_id: u64, address: &str) -> Result<u128, FailureKind>;
}

/// Deterministic chain double for one chain (Base Sepolia testnet
/// by default; testnet only, never a live-money stand-in).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FakeChain {
    chain_id: u64,
    block: u64,
    balance_wei: u128,
}

impl FakeChain {
    #[must_use]
    pub const fn new(block: u64, balance_wei: u128) -> Self {
        Self {
            chain_id: 84532,
            block,
            balance_wei,
        }
    }

    #[must_use]
    pub const fn with_chain(chain_id: u64, block: u64, balance_wei: u128) -> Self {
        Self {
            chain_id,
            block,
            balance_wei,
        }
    }
}

impl ChainReader for FakeChain {
    fn block_number(&self, chain_id: u64) -> Result<u64, FailureKind> {
        if chain_id == self.chain_id {
            Ok(self.block)
        } else {
            Err(FailureKind::ChainUnavailable)
        }
    }

    fn balance_wei(&self, chain_id: u64, _address: &str) -> Result<u128, FailureKind> {
        if chain_id == self.chain_id {
            Ok(self.balance_wei)
        } else {
            Err(FailureKind::ChainUnavailable)
        }
    }
}
