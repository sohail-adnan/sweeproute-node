//! Module registry for the operator node (CONTRACTS.md C28).
//! Feature flags here decide which modules the binary wires at startup.
//!
//! One registry is the single place that names every optional module,
//! the routes it mounts, the worker it spawns and the migrations it owns.
//! Compile-time Cargo features decide what is present in the binary.
//! Runtime configuration may disable a compiled module, and it may never
//! enable a module that was not compiled in. The cloud control plane is
//! only the `config-sync` module: losing it never disables the local
//! merchant API, invoice, watcher, sweeper or webhook modules, because
//! payment settlement is on chain and the operator node is the single
//! point of contact for its merchants.

mod effects;

pub use effects::{
    declared_adapters, validate_manifests, ChainReader, Clock, Effect, FailureKind, FakeChain,
    FakeClock, ModuleManifest, RecordingWebhook, WebhookSink, CORE_ADAPTERS,
};

/// Every optional module of the operator node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Module {
    MerchantApi,
    Invoice,
    Watcher,
    Sweeper,
    Webhook,
    Dashboard,
    Escrow,
    Backup,
    Alerts,
    ConfigSync,
    Jobs,
    Analytics,
    Payouts,
    RemotePatch,
}

impl Module {
    pub const ALL: [Self; 14] = [
        Self::MerchantApi,
        Self::Invoice,
        Self::Watcher,
        Self::Sweeper,
        Self::Webhook,
        Self::Dashboard,
        Self::Escrow,
        Self::Backup,
        Self::Alerts,
        Self::ConfigSync,
        Self::Jobs,
        Self::Analytics,
        Self::Payouts,
        Self::RemotePatch,
    ];

    /// Modules that must keep working with no cloud control plane.
    pub const LOCAL_WITHOUT_CLOUD: [Self; 5] = [
        Self::MerchantApi,
        Self::Invoice,
        Self::Watcher,
        Self::Sweeper,
        Self::Webhook,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::MerchantApi => "merchant-api",
            Self::Invoice => "invoice",
            Self::Watcher => "watcher",
            Self::Sweeper => "sweeper",
            Self::Webhook => "webhook",
            Self::Dashboard => "dashboard",
            Self::Escrow => "escrow",
            Self::Backup => "backup",
            Self::Alerts => "alerts",
            Self::ConfigSync => "config-sync",
            Self::Jobs => "jobs",
            Self::Analytics => "analytics",
            Self::Payouts => "payouts",
            Self::RemotePatch => "remote-patch",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let name = raw.trim().to_ascii_lowercase().replace('_', "-");
        Self::ALL
            .into_iter()
            .find(|module| module.name() == name)
            .ok_or_else(|| format!("unknown module '{raw}'"))
    }

    /// Whether this module was compiled into this binary.
    #[must_use]
    pub const fn compiled_in(self) -> bool {
        match self {
            Self::MerchantApi => cfg!(feature = "merchant-api"),
            Self::Invoice => cfg!(feature = "invoice"),
            Self::Watcher => cfg!(feature = "watcher"),
            Self::Sweeper => cfg!(feature = "sweeper"),
            Self::Webhook => cfg!(feature = "webhook"),
            Self::Dashboard => cfg!(feature = "dashboard"),
            Self::Escrow => cfg!(feature = "escrow"),
            Self::Backup => cfg!(feature = "backup"),
            Self::Alerts => cfg!(feature = "alerts"),
            Self::ConfigSync => cfg!(feature = "config-sync"),
            Self::Jobs => cfg!(feature = "jobs"),
            Self::Analytics => cfg!(feature = "analytics"),
            Self::Payouts => cfg!(feature = "payouts"),
            Self::RemotePatch => cfg!(feature = "remote-patch"),
        }
    }

    /// Routes mounted only while this module is enabled.
    #[must_use]
    pub const fn routes(self) -> &'static [&'static str] {
        match self {
            Self::MerchantApi => &["/api/v1/invoices"],
            Self::Invoice => &[
                "/api/payments",
                "/api/checkout/{id}",
                "/api/checkout/{id}/qr.svg",
            ],
            Self::Watcher => &["/api/watcher/status"],
            Self::Sweeper => &[
                "/api/sweeps",
                "/api/sweeps/trigger",
                "/api/sweeps/{id}/submitted",
                "/api/sweeps/{id}/confirmed",
                "/api/sweeps/{id}/requeue",
                "/api/projects/{id}/sweep-settings",
            ],
            Self::Webhook => &[
                "/api/projects/{id}/webhook",
                "/api/webhooks/deliveries",
                "/api/webhooks/deliveries/{id}/retry",
            ],
            Self::Dashboard => &["/api/overview", "/*spa"],
            Self::Escrow => &["/api/escrow"],
            Self::Backup => &["/api/backup/status"],
            Self::Alerts => &["/api/alerts"],
            Self::ConfigSync => &[
                "/api/cloud/status",
                "/api/platform-collector/veto",
                "/api/platform-collector/audit",
            ],
            // Worker only: jobs mounts no HTTP routes.
            Self::Jobs => &[],
            Self::Analytics => &["/api/analytics/funnel"],
            Self::Payouts => &[
                "/api/payouts",
                "/api/payouts/{id}",
                "/api/payouts/{id}/otp",
                "/api/payouts/{id}/approve",
                "/api/payouts/{id}/submit",
            ],
            Self::RemotePatch => &[
                "/api/remote-patches",
                "/api/remote-patches/kill-switch",
                "/api/remote-patches/{id}/approve",
                "/api/remote-patches/{id}/reject",
                "/api/remote-patches/{id}/apply",
                "/api/remote-patches/{id}/rollback",
            ],
        }
    }

    /// Background worker spawned only while this module is enabled.
    #[must_use]
    pub const fn worker(self) -> Option<&'static str> {
        match self {
            Self::Watcher => Some("watcher"),
            Self::Sweeper => Some("sweeper"),
            Self::Webhook => Some("webhook"),
            Self::Backup => Some("backup"),
            Self::Alerts => Some("alerts"),
            Self::Jobs => Some("jobs"),
            _ => None,
        }
    }

    /// Migrations this module owns. Ownership is recorded here so a
    /// future per-module migration split has one source of truth. The
    /// shared schema migrations still all run on every build: skipping
    /// one on an existing database is not safe, and an unused table is
    /// harmless, so no migration is skipped today.
    #[must_use]
    pub const fn migrations(self) -> &'static [&'static str] {
        match self {
            Self::Invoice => &["0001_init.sql", "0002_stage4.sql"],
            Self::Payouts => &["0016_foundation_payouts.sql"],
            Self::RemotePatch => &["0017_remote_patch.sql"],
            Self::Watcher => &["0003_audit_fixes.sql"],
            Self::Sweeper => &[
                "0004_p0_1_exact_sweep_confirm.sql",
                "0005_p0_2_idempotent_sweep.sql",
                "0012_external_sweep_reconcile.sql",
            ],
            Self::Webhook => &["0006_webhook_lease.sql", "0007_secret_refs.sql"],
            _ => &[],
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::MerchantApi => 0,
            Self::Invoice => 1,
            Self::Watcher => 2,
            Self::Sweeper => 3,
            Self::Webhook => 4,
            Self::Dashboard => 5,
            Self::Escrow => 6,
            Self::Backup => 7,
            Self::Alerts => 8,
            Self::ConfigSync => 9,
            Self::Jobs => 10,
            Self::Analytics => 11,
            Self::Payouts => 12,
            Self::RemotePatch => 13,
        }
    }
}

/// The set of modules enabled for one running node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleSet {
    enabled: [bool; 14],
}

impl ModuleSet {
    /// Every compiled-in module enabled, nothing else.
    #[must_use]
    pub fn all_compiled() -> Self {
        let mut set = Self {
            enabled: [false; 14],
        };
        for module in Module::ALL {
            set.enabled[module.index()] = module.compiled_in();
        }
        set
    }

    /// Core only: health, authentication and project records, with every
    /// optional module off.
    #[must_use]
    pub const fn minimal() -> Self {
        Self {
            enabled: [false; 14],
        }
    }

    /// Resolve runtime configuration against what was compiled in.
    ///
    /// `disabled_csv` turns compiled modules off. `enabled_csv` may only
    /// name compiled modules; naming an absent module is an error, so
    /// runtime configuration can never enable what the binary lacks.
    /// Unknown names and a module named in both lists are also errors,
    /// so a typing mistake fails closed at startup.
    pub fn resolve(disabled_csv: &str, enabled_csv: &str) -> Result<Self, String> {
        Self::resolve_from(Self::all_compiled(), disabled_csv, enabled_csv)
    }

    fn resolve_from(compiled: Self, disabled_csv: &str, enabled_csv: &str) -> Result<Self, String> {
        let mut set = compiled;
        for raw in enabled_csv.split(',').filter(|s| !s.trim().is_empty()) {
            let module = Module::parse(raw)?;
            if !compiled.is_enabled(module) {
                return Err(format!(
                    "module '{}' is not compiled into this binary and cannot be enabled at runtime",
                    module.name()
                ));
            }
        }
        for raw in disabled_csv.split(',').filter(|s| !s.trim().is_empty()) {
            let module = Module::parse(raw)?;
            if enabled_csv
                .split(',')
                .any(|s| Module::parse(s).is_ok_and(|m| m == module))
            {
                return Err(format!(
                    "module '{}' is named as both enabled and disabled",
                    module.name()
                ));
            }
            set.enabled[module.index()] = false;
        }
        Ok(set)
    }

    #[must_use]
    pub const fn is_enabled(self, module: Module) -> bool {
        self.enabled[module.index()]
    }

    #[must_use]
    pub fn enabled_names(self) -> Vec<&'static str> {
        Module::ALL
            .into_iter()
            .filter(|module| self.is_enabled(*module))
            .map(Module::name)
            .collect()
    }

    /// Workers to spawn for this set, in registry order.
    #[must_use]
    pub fn worker_names(self) -> Vec<&'static str> {
        Module::ALL
            .into_iter()
            .filter(|module| self.is_enabled(*module))
            .filter_map(Module::worker)
            .collect()
    }

    /// Routes to mount for this set, in registry order.
    #[must_use]
    pub fn route_paths(self) -> Vec<&'static str> {
        Module::ALL
            .into_iter()
            .filter(|module| self.is_enabled(*module))
            .flat_map(Module::routes)
            .copied()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Module, ModuleSet};

    #[test]
    fn c28_runtime_disable_never_enables_absent() {
        // A binary compiled without escrow and dashboard.
        let mut compiled = ModuleSet::all_compiled();
        compiled.enabled[Module::Escrow.index()] = false;
        compiled.enabled[Module::Dashboard.index()] = false;
        let err = ModuleSet::resolve_from(compiled, "", "escrow")
            .expect_err("absent module must not enable");
        assert!(err.contains("not compiled"), "{err}");
        // Disabling a compiled module works, and only that module goes off.
        let set =
            ModuleSet::resolve_from(compiled, "watcher", "").expect("disable compiled module");
        assert!(!set.is_enabled(Module::Watcher));
        assert!(set.is_enabled(Module::Sweeper));
        // Unknown names and contradictions fail closed.
        assert!(ModuleSet::resolve_from(compiled, "nope", "").is_err());
        assert!(ModuleSet::resolve_from(compiled, "watcher", "watcher").is_err());
    }

    #[test]
    fn c28_all_and_minimal_module_sets() {
        let all = ModuleSet::resolve("", "").expect("all compiled");
        for module in Module::ALL {
            assert_eq!(
                all.is_enabled(module),
                module.compiled_in(),
                "{}",
                module.name()
            );
        }
        let minimal = ModuleSet::resolve(
            "merchant-api,invoice,watcher,sweeper,webhook,dashboard,escrow,backup,alerts,config-sync,jobs",
            "",
        )
        .expect("minimal set");
        assert_eq!(minimal, ModuleSet::minimal());
        assert_eq!(minimal.enabled_names().len(), 0);
        assert_eq!(minimal.worker_names().len(), 0);
        assert_eq!(minimal.route_paths().len(), 0);
    }

    #[test]
    fn c28_disabled_module_has_no_routes_or_worker() {
        for module in Module::ALL {
            let set = ModuleSet::resolve(module.name(), "").expect("disable one");
            assert!(!set.is_enabled(module), "{}", module.name());
            for route in module.routes() {
                assert!(!set.route_paths().contains(route), "{route} still mounted");
            }
            if let Some(worker) = module.worker() {
                assert!(
                    !set.worker_names().contains(&worker),
                    "{worker} still spawned"
                );
            }
        }
    }

    #[test]
    fn c28_cloud_outage_keeps_local_modules() {
        // Cloud gone: config-sync off, every local money-path module on.
        let set = ModuleSet::resolve("config-sync", "").expect("cloud outage set");
        assert!(!set.is_enabled(Module::ConfigSync));
        for module in Module::LOCAL_WITHOUT_CLOUD {
            assert_eq!(
                set.is_enabled(module),
                module.compiled_in(),
                "local module {} must survive a cloud outage",
                module.name()
            );
        }
        assert!(!set.route_paths().contains(&"/api/cloud/status"));
        assert!(
            set.route_paths().contains(&"/api/v1/invoices") || !Module::MerchantApi.compiled_in()
        );
    }
}
