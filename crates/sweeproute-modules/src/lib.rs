//! Module registry for the operator node (CONTRACTS.md C28).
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
}

impl Module {
    pub const ALL: [Self; 10] = [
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
            Self::Backup | Self::Alerts => &[],
            Self::ConfigSync => &["/api/cloud/status"],
        }
    }

    /// Background worker spawned only while this module is enabled.
    #[must_use]
    pub const fn worker(self) -> Option<&'static str> {
        match self {
            Self::Watcher => Some("watcher"),
            Self::Sweeper => Some("sweeper"),
            Self::Webhook => Some("webhook"),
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
            Self::Watcher => &["0003_audit_fixes.sql"],
            Self::Sweeper => &[
                "0004_p0_1_exact_sweep_confirm.sql",
                "0005_p0_2_idempotent_sweep.sql",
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
        }
    }
}

/// The set of modules enabled for one running node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleSet {
    enabled: [bool; 10],
}

impl ModuleSet {
    /// Every compiled-in module enabled, nothing else.
    #[must_use]
    pub fn all_compiled() -> Self {
        let mut set = Self {
            enabled: [false; 10],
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
            enabled: [false; 10],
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

/// A side effect a module may need. Declaring it here is the only way
/// direct access to it is allowed, and only in a declared adapter
/// file (see [`declared_adapters`]). This is the Blood principle --
/// no hidden effects, failures declared up front -- expressed in
/// plain Rust; no new language is adopted.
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
                failures: &[InvalidInput, Unauthorized, DbUnavailable, ClockUnavailable],
                adapters: &["src/api/merchant.rs"],
            },
            Self::Invoice => ModuleManifest {
                module: self,
                needs: &[Db, Clock, Chain, Webhook],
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
                adapters: &["src/sweeper.rs", "src/api/sweep.rs", "src/db/sweeps.rs"],
            },
            Self::Webhook => ModuleManifest {
                module: self,
                needs: &[Db, Clock, Network, Env, Webhook, Fs],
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
                failures: &[
                    ConfigInvalid,
                    DbUnavailable,
                    FsUnavailable,
                    ClockUnavailable,
                    ProcessUnavailable,
                ],
                adapters: &["src/secrets.rs"],
            },
            Self::Alerts => ModuleManifest {
                module: self,
                needs: &[Db, Network, Webhook, Clock, Env],
                failures: &[
                    ConfigInvalid,
                    DbUnavailable,
                    NetworkUnavailable,
                    WebhookDeliveryFailed,
                    ClockUnavailable,
                ],
                adapters: &["src/webhooks.rs"],
            },
            Self::ConfigSync => ModuleManifest {
                module: self,
                needs: &[Db, Network, Clock, Env],
                failures: &[
                    ConfigInvalid,
                    DbUnavailable,
                    NetworkUnavailable,
                    ClockUnavailable,
                ],
                adapters: &["src/cloud.rs"],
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

/// Core (non-module) adapter files: startup, auth, the shared
/// database layer and secret store. They are declared here so their
/// direct effects are visible in the same place as module effects.
pub const CORE_ADAPTERS: &[&str] = &[
    "src/main.rs",
    "src/api.rs",
    "src/api/account.rs",
    "src/api/session.rs",
    "src/auth.rs",
    "src/db.rs",
    "src/db/ledger.rs",
    "src/db/records.rs",
    "src/db/users.rs",
    "src/integrity.rs",
    "src/secrets.rs",
];

/// Every file allowed direct side-effect access, with the exact
/// effects allowed in it. The gate test scans production source and
/// fails on any direct access outside this table, so a new effect
/// must be declared here (and in a manifest) before it can land.
#[must_use]
pub fn declared_adapters() -> &'static [(&'static str, &'static [Effect])] {
    use Effect::{Chain, Clock, Db, Env, Fs, Network, Process, Webhook};
    &[
        ("src/api/account.rs", &[Clock]),
        ("src/api/checkout.rs", &[Clock]),
        ("src/api/dashboard.rs", &[Network, Chain]),
        ("src/api/session.rs", &[Env, Clock]),
        ("src/api/sweep.rs", &[Network]),
        ("src/api/webhook_config.rs", &[Webhook]),
        ("src/api.rs", &[Webhook]),
        ("src/auth.rs", &[Clock]),
        ("src/cloud.rs", &[Network]),
        ("src/db/ledger.rs", &[Db, Webhook]),
        ("src/db/records.rs", &[Webhook]),
        ("src/db/sweeps.rs", &[Clock, Db, Webhook]),
        ("src/db/users.rs", &[Clock, Db]),
        ("src/db/webhook_secrets.rs", &[Db]),
        ("src/db/webhooks.rs", &[Db, Webhook]),
        ("src/db.rs", &[Clock, Db, Webhook]),
        ("src/escrow.rs", &[Network, Chain]),
        ("src/integrity.rs", &[Clock, Network, Chain]),
        ("src/main.rs", &[Env, Network, Process]),
        ("src/qr.rs", &[Clock]),
        ("src/rpc.rs", &[Network, Chain]),
        ("src/secrets.rs", &[Fs, Env, Process]),
        ("src/sweeper.rs", &[Env, Clock, Network, Chain]),
        ("src/watcher.rs", &[Env, Clock, Network, Chain]),
        ("src/webhooks.rs", &[Env, Clock, Network, Db, Webhook]),
    ]
}

/// Check every manifest is complete and consistent with the adapter
/// table. Fails closed with the first problem named.
pub fn validate_manifests() -> Result<(), String> {
    let table = declared_adapters();
    for (i, (path, _)) in table.iter().enumerate() {
        if table[..i].iter().any(|(p, _)| p == path) {
            return Err(format!("adapter '{path}' declared twice"));
        }
        let owned = Module::ALL
            .into_iter()
            .any(|m| m.manifest().adapters.contains(path));
        if !owned && !CORE_ADAPTERS.contains(path) {
            return Err(format!(
                "adapter '{path}' is in no module manifest and is not a core adapter"
            ));
        }
    }
    for module in Module::ALL {
        let manifest = module.manifest();
        if manifest.needs.is_empty() || manifest.failures.is_empty() || manifest.adapters.is_empty()
        {
            return Err(format!("module '{}' manifest is incomplete", module.name()));
        }
        for (i, need) in manifest.needs.iter().enumerate() {
            if manifest.needs[..i].contains(need) {
                return Err(format!(
                    "module '{}' declares need '{}' twice",
                    module.name(),
                    need.name()
                ));
            }
            if !manifest.failures.contains(&need.failure()) {
                return Err(format!(
                    "module '{}' needs '{}' but does not declare failure '{}'",
                    module.name(),
                    need.name(),
                    need.failure().name()
                ));
            }
        }
        for adapter in manifest.adapters {
            if let Some((_, effects)) = table.iter().find(|(p, _)| p == adapter) {
                for effect in *effects {
                    if !manifest.needs.contains(effect) {
                        return Err(format!(
                            "module '{}' adapter '{adapter}' may touch '{}' which the module does not declare",
                            module.name(),
                            effect.name()
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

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
            "merchant-api,invoice,watcher,sweeper,webhook,dashboard,escrow,backup,alerts,config-sync",
            "",
        )
        .expect("minimal set");
        assert_eq!(minimal, ModuleSet::minimal());
        assert!(minimal.enabled_names().is_empty());
        assert!(minimal.worker_names().is_empty());
        assert!(minimal.route_paths().is_empty());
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
