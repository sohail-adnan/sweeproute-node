//! Typed startup configuration, loaded with Figment — the ONE
//! place the node reads its environment.
//!
//! Sources, highest precedence first: environment, then the optional
//! TOML file named by `CONFIG_FILE`, then the defaults below.
//! Figment `merge` prefers later providers (docs.rs/figment), so the
//! file is merged first and the environment second.
//!
//! Every application setting lives here exactly once, as a field
//! with its environment name, default and validation: adding a new
//! variable is one field declaration plus reading the typed field
//! at the consumer, and moving a provider or path is a deployment
//! value change only — no code change. Consumers read the process
//! snapshot through [`settings`]; `main` installs it with [`init`]
//! from the strict [`Config::load`] before any worker starts.
//!
//! Strict secret rule: this struct has no plaintext secret fields.
//! `#[serde(deny_unknown_fields)]` makes a plaintext key in the file
//! (for example `session_secret = "..."`) a load error, and the
//! secret-reference fields (`setup_token_ref`,
//! `fiat_webhook_secret_ref`, `operator_key_secret_ref`) hold
//! `secret://file/<name>` references only (see
//! `crate::secrets::SecretRef`). Secret VALUES stay with
//! `secrets::env_secret`, which strict-parses its own `*_REF`
//! variables; they are never duplicated here.
//!
//! Bootstrap reads: a small named set of environment reads cannot
//! go through the snapshot. Inside this module: `CONFIG_FILE`
//! (names the file the snapshot itself loads from) and
//! [`legacy_setup_token`] (the one-time setup credential value,
//! imported once by `main`; a value, so it can never be a field).
//! Outside this module the only remaining reads are the secret
//! provider's own bootstrap in `secrets` (provider selection,
//! master-key import, the by-name secret resolver) and the OpenBao
//! provider token import in `openbao` — a provider cannot fetch
//! its own credentials through itself. The
//! `env_centralization_gate` test names every one of them and
//! fails the build on any other direct environment read in `src/`.
//!
//! Raw fields: settings whose legacy readers were lenient
//! (parse-or-default, exact-`true`, untrimmed) are stored as raw
//! strings and interpreted by the typed accessors below, which
//! reproduce the legacy semantics exactly — defaults, clamps and
//! fallbacks included. In the TOML file, raw fields are strings.

use std::sync::OnceLock;

use figment::{
    providers::{Env, Format, Toml},
    Figment,
};
use serde::Deserialize;

/// The keys whose fields are typed (numbers, and the one
/// exact-`true` boolean): Figment's default value parser types
/// their environment values, exactly as the pre-centralization
/// Figment load did. Every other key in [`ENV_KEYS`] feeds a raw
/// string field and is read through the string-preserving parser
/// in [`Config::load`].
const STRICT_ENV_KEYS: &[&str] = &[
    "PORT",
    "ALLOW_DEV_DEFAULTS",
    "SECRET_ROTATION_MAX_AGE_DAYS",
    "CHAIN_PROOF_REFRESH_SECS",
    "SIGNED_CONFIG_SYNC_SECS",
];

/// Environment keys Figment may read. `Env::only` keeps unrelated
/// process environment out of extraction, which is what makes
/// `deny_unknown_fields` usable for the file source too.
const ENV_KEYS: &[&str] = &[
    "PORT",
    "ALLOWED_ORIGIN",
    "ALLOW_DEV_DEFAULTS",
    "SECRET_ROTATION_MAX_AGE_DAYS",
    "CHAIN_PROOF_REFRESH_SECS",
    "SIGNED_CONFIG_SYNC_SECS",
    "SWEEPROUTE_DISABLED_MODULES",
    "SWEEPROUTE_ENABLED_MODULES",
    "CLOUD_CONTROL_PLANE_URLS",
    "INIT_CODE_HASH",
    "BSC_TESTNET_USDT",
    "BASE_FACTORY",
    "BASE_SEPOLIA_FACTORY",
    "BSC_FACTORY",
    "BSC_TESTNET_FACTORY",
    "SETUP_TOKEN_REF",
    "DATA_DIR",
    "SECRET_DIR",
    "SIGNED_CONFIG_CACHE_PATH",
    "OPERATOR_ID",
    "CLOUD_CONFIG_KEY_ID",
    "CLOUD_CONFIG_PUBLIC_KEY_HEX",
    "OPERATOR_KEY_ID",
    "OPERATOR_KEY_SECRET_REF",
    "OPERATOR_MAX_PLATFORM_FLAT_MICROS",
    "OPERATOR_MAX_PLATFORM_BPS",
    "OPERATOR_COLLECTOR_MIN_NOTICE_SECS",
    "OPERATOR_COLLECTOR_VETO",
    "PLATFORM_COLLECTOR_8453",
    "PLATFORM_COLLECTOR_84532",
    "PLATFORM_COLLECTOR_56",
    "PLATFORM_COLLECTOR_97",
    "WATCHER_START_BLOCK_8453",
    "WATCHER_START_BLOCK_84532",
    "WATCHER_START_BLOCK_56",
    "WATCHER_START_BLOCK_97",
    "BASE_CONFIRMATIONS",
    "BASE_SEPOLIA_CONFIRMATIONS",
    "BSC_CONFIRMATIONS",
    "BSC_TESTNET_CONFIRMATIONS",
    "RELAYER_URL",
    "RELAYER_ADDRESS",
    "RELAYER_MIN_GAS_WEI",
    "SWEEPER_INTERVAL_SECS",
    "SWEEP_STUCK_ALERT_SECS",
    "SWEEP_RECONCILE",
    "SWEEP_RECONCILE_AFTER_SECS",
    "WATCHER_POLL_SECS",
    "WATCHER_INITIAL_LOOKBACK_BLOCKS",
    "WEBHOOK_POLL_SECS",
    "SWEEP_RECONCILE_LOOKBACK_BLOCKS",
    "ALERT_CHECK_SECS",
    "STUCK_SWEEP_ALERT_SECS",
    "BACKUP_DIR",
    "BACKUP_MAX_AGE_SECS",
    "BACKUP_CHECK_SECS",
    "COOKIE_SECURE",
    "ALLOW_INSECURE_HTTP_WEBHOOKS",
    "TELEMETRY_ENABLED",
    "OTLP_ENDPOINT",
    "SENTRY_DSN",
    "OPENBAO_ADDR",
    "BAO_ADDR",
    "VAULT_ADDR",
    "OPENBAO_MOUNT",
    "OPENBAO_SKIP_VERIFY",
    "SWEEPROUTE_REMOTE_PATCH_PUBKEY_HEX",
    "SECRET_BACKUP_PASSPHRASE_FILE",
    "SECRET_BACKUP_AGE_RECIPIENT",
    "SECRET_BACKUP_AGE_IDENTITY_FILE",
    "FIAT_WEBHOOK_SECRET_REF",
    "EMAIL_PROVIDER_SECRET_REF",
    "MAINNET_ENABLED",
    "BASE_MAINNET_TOKEN",
    "BSC_MAINNET_TOKEN",
    "PLATFORM_SAFE_COLLECTOR",
    "PLATFORM_TREASURY_SAFE",
    "SHOPIFY_CLIENT_ID",
    "SHOPIFY_CLIENT_SECRET_REF",
    "SHOPIFY_REDIRECT_URI",
    "SHOPIFY_SCOPES",
    "SHOPIFY_API_BASE_URL",
    "GMAIL_OAUTH_CLIENT_ID",
    "GMAIL_OAUTH_CLIENT_SECRET_REF",
    "GMAIL_OAUTH_REDIRECT_URI",
    "GMAIL_API_BASE_URL",
    "GMAIL_POLL_SECS",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub port: u16,
    pub allowed_origin: Option<String>,
    /// Only exact `true` enables dev defaults, as before Figment.
    #[serde(deserialize_with = "exact_true")]
    pub allow_dev_defaults: bool,
    pub secret_rotation_max_age_days: u64,
    pub chain_proof_refresh_secs: u64,
    pub signed_config_sync_secs: u64,
    pub sweeproute_disabled_modules: String,
    pub sweeproute_enabled_modules: String,
    pub cloud_control_plane_urls: Option<String>,
    pub init_code_hash: Option<String>,
    pub bsc_testnet_usdt: Option<String>,
    pub base_factory: Option<String>,
    pub base_sepolia_factory: Option<String>,
    pub bsc_factory: Option<String>,
    pub bsc_testnet_factory: Option<String>,
    /// Reference only; plaintext is refused in `validate`.
    pub setup_token_ref: Option<String>,
    // Directory roots shared by the backup, secret-store and
    // signed-config consumers (each legacy reader trimmed).
    pub data_dir: Option<String>,
    pub secret_dir: Option<String>,
    pub signed_config_cache_path: Option<String>,
    // Signed-config pin and operator key (references/identifiers
    // only; the parse functions in `signed_config` own validation).
    pub operator_id: Option<String>,
    pub cloud_config_key_id: Option<String>,
    pub cloud_config_public_key_hex: Option<String>,
    pub operator_key_id: Option<String>,
    pub operator_key_secret_ref: Option<String>,
    // Operator collector limits: raw strings, parsed strictly with
    // the legacy error messages by `signed_config::collector`.
    pub operator_max_platform_flat_micros: Option<String>,
    pub operator_max_platform_bps: Option<String>,
    pub operator_collector_min_notice_secs: Option<String>,
    pub operator_collector_veto: Option<String>,
    // Per-chain collector pins (`PLATFORM_COLLECTOR_<chainId>` for
    // the four chains a factory can be configured for).
    pub platform_collector_8453: Option<String>,
    pub platform_collector_84532: Option<String>,
    pub platform_collector_56: Option<String>,
    pub platform_collector_97: Option<String>,
    // Per-chain watcher start blocks (`WATCHER_START_BLOCK_<chainId>`),
    // raw: the legacy reader parsed the untrimmed value.
    pub watcher_start_block_8453: Option<String>,
    pub watcher_start_block_84532: Option<String>,
    pub watcher_start_block_56: Option<String>,
    pub watcher_start_block_97: Option<String>,
    // Per-chain RPC confirmation counts, raw (parse-or-default,
    // minimum 1, in the accessors).
    pub base_confirmations: Option<String>,
    pub base_sepolia_confirmations: Option<String>,
    pub bsc_confirmations: Option<String>,
    pub bsc_testnet_confirmations: Option<String>,
    // Sweeper / relayer.
    pub relayer_url: Option<String>,
    pub relayer_address: Option<String>,
    /// Raw: the legacy reader trimmed, then parsed-or-defaulted.
    pub relayer_min_gas_wei: Option<String>,
    pub sweeper_interval_secs: Option<String>,
    pub sweep_stuck_alert_secs: Option<String>,
    pub sweep_reconcile: Option<String>,
    pub sweep_reconcile_after_secs: Option<String>,
    // Watcher / webhook / reconcile / alerts intervals, raw
    // (parse-or-default with the legacy clamps, in the accessors).
    pub watcher_poll_secs: Option<String>,
    pub watcher_initial_lookback_blocks: Option<String>,
    pub webhook_poll_secs: Option<String>,
    pub sweep_reconcile_lookback_blocks: Option<String>,
    pub alert_check_secs: Option<String>,
    pub stuck_sweep_alert_secs: Option<String>,
    // Backup.
    pub backup_dir: Option<String>,
    pub backup_max_age_secs: Option<String>,
    pub backup_check_secs: Option<String>,
    // Exact-`true` opt-ins, raw: the legacy readers compared the
    // untrimmed value, and the accessors keep that.
    pub cookie_secure: Option<String>,
    pub allow_insecure_http_webhooks: Option<String>,
    pub telemetry_enabled: Option<String>,
    // Telemetry endpoints: blank means unset, content untrimmed
    // (the legacy filter kept the original value).
    pub otlp_endpoint: Option<String>,
    pub sentry_dsn: Option<String>,
    // OpenBao provider settings (its token stays a bootstrap read
    // in `openbao`: a credential, never a config field). Raw and
    // untrimmed, as the legacy reader used them.
    pub openbao_addr: Option<String>,
    pub bao_addr: Option<String>,
    pub vault_addr: Option<String>,
    pub openbao_mount: Option<String>,
    /// Presence alone is the signal, as with the legacy reader.
    pub openbao_skip_verify: Option<String>,
    /// Raw public-key hex for the remote-patch verifier; the legacy
    /// reader passed the value through untrimmed.
    pub sweeproute_remote_patch_pubkey_hex: Option<String>,
    // Secret-backup tool paths (the files hold the credentials;
    // these fields hold only their paths).
    pub secret_backup_passphrase_file: Option<String>,
    pub secret_backup_age_recipient: Option<String>,
    pub secret_backup_age_identity_file: Option<String>,
    /// Reference only, like `setup_token_ref`.
    pub fiat_webhook_secret_ref: Option<String>,
    /// Email provider (feature `email-outbox`): the provider's
    /// whole configuration is a document in the secret manager;
    /// only its `secret://` reference lives here.
    /// Reference only, like `setup_token_ref`.
    pub email_provider_secret_ref: Option<String>,
    // Mainnet readiness (C31): mainnet is a config change only.
    /// Raw exact-`true` opt-in: mainnet chains (8453, 56) stay
    /// refused while this is anything else, however they are
    /// configured (see `resolve_factories` in `config::mainnet`).
    pub mainnet_enabled: Option<String>,
    /// Optional deployment pins for the mainnet tokens. The token
    /// addresses themselves are pinned once in `sweeproute-core`
    /// constants; a set field must equal that pin or startup fails
    /// closed (see `validate`).
    pub base_mainnet_token: Option<String>,
    pub bsc_mainnet_token: Option<String>,
    /// Platform collector Safe (2-of-3) address for mainnet day.
    /// An address only, never a key; on mainnet it is also the
    /// value the `PLATFORM_COLLECTOR_<chainId>` pins carry.
    pub platform_safe_collector: Option<String>,
    /// Platform treasury Safe (3-of-5) address for mainnet day.
    /// An address only; the node never transacts with it.
    pub platform_treasury_safe: Option<String>,
    // Shopify product integration (feature `shopify`). The client
    // secret is a credential, so only its `secret://` reference
    // lives here; the value stays with the secret provider.
    pub shopify_client_id: Option<String>,
    /// Reference only, like `setup_token_ref`.
    pub shopify_client_secret_ref: Option<String>,
    pub shopify_redirect_uri: Option<String>,
    /// Comma-separated access scopes requested at install.
    pub shopify_scopes: Option<String>,
    /// Token-endpoint base override for dev stores and tests.
    /// Unset means the shop's own `https://{shop}` host, which is
    /// the only production-correct value.
    pub shopify_api_base_url: Option<String>,
    // Gmail bank-alert channel (feature `fiat-gmail`). The OAuth
    // client belongs to the operator's Google Cloud project; the
    // client secret is a credential, so only its `secret://`
    // reference lives here, like the Shopify secret.
    pub gmail_oauth_client_id: Option<String>,
    /// Reference only, like `setup_token_ref`.
    pub gmail_oauth_client_secret_ref: Option<String>,
    pub gmail_oauth_redirect_uri: Option<String>,
    /// Gmail API base override for tests. Unset means
    /// `https://gmail.googleapis.com`, the only
    /// production-correct value.
    pub gmail_api_base_url: Option<String>,
    /// Raw `GMAIL_POLL_SECS` field; the accessor below owns the
    /// default and clamp, like the other poll intervals.
    pub gmail_poll_secs: Option<String>,
    // Embedded card on-ramp (feature `onramp-embed`). The provider
    // name selects the adapter; credentials are credentials, so
    // only their `secret://` references live here, like the
    // Shopify and Gmail secrets.
    pub onramp_provider: Option<String>,
    /// Reference only, like `gmail_oauth_client_secret_ref`.
    pub onramp_api_key_ref: Option<String>,
    /// Reference only.
    pub onramp_webhook_secret_ref: Option<String>,
    /// Provider API base override for staging and tests. Unset
    /// means the provider's staging host; this build has no
    /// production mode (see `crate::onramp_embed`).
    pub onramp_api_base_url: Option<String>,
    /// Who bears the provider fee: `payer` (the default) or
    /// `merchant`. A raw field; the accessor in
    /// `crate::onramp_embed` owns the parsing.
    pub onramp_fee_bearer: Option<String>,
    /// The referrer domain the provider has on file for this
    /// operator; the provider's session API requires it.
    pub onramp_referrer_domain: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: 8080,
            allowed_origin: None,
            allow_dev_defaults: false,
            secret_rotation_max_age_days: 90,
            chain_proof_refresh_secs: 300,
            signed_config_sync_secs: 300,
            sweeproute_disabled_modules: String::new(),
            sweeproute_enabled_modules: String::new(),
            cloud_control_plane_urls: None,
            init_code_hash: None,
            bsc_testnet_usdt: None,
            base_factory: None,
            base_sepolia_factory: None,
            bsc_factory: None,
            bsc_testnet_factory: None,
            setup_token_ref: None,
            data_dir: None,
            secret_dir: None,
            signed_config_cache_path: None,
            operator_id: None,
            cloud_config_key_id: None,
            cloud_config_public_key_hex: None,
            operator_key_id: None,
            operator_key_secret_ref: None,
            operator_max_platform_flat_micros: None,
            operator_max_platform_bps: None,
            operator_collector_min_notice_secs: None,
            operator_collector_veto: None,
            platform_collector_8453: None,
            platform_collector_84532: None,
            platform_collector_56: None,
            platform_collector_97: None,
            watcher_start_block_8453: None,
            watcher_start_block_84532: None,
            watcher_start_block_56: None,
            watcher_start_block_97: None,
            base_confirmations: None,
            base_sepolia_confirmations: None,
            bsc_confirmations: None,
            bsc_testnet_confirmations: None,
            relayer_url: None,
            relayer_address: None,
            relayer_min_gas_wei: None,
            sweeper_interval_secs: None,
            sweep_stuck_alert_secs: None,
            sweep_reconcile: None,
            sweep_reconcile_after_secs: None,
            watcher_poll_secs: None,
            watcher_initial_lookback_blocks: None,
            webhook_poll_secs: None,
            sweep_reconcile_lookback_blocks: None,
            alert_check_secs: None,
            stuck_sweep_alert_secs: None,
            backup_dir: None,
            backup_max_age_secs: None,
            backup_check_secs: None,
            cookie_secure: None,
            allow_insecure_http_webhooks: None,
            telemetry_enabled: None,
            otlp_endpoint: None,
            sentry_dsn: None,
            openbao_addr: None,
            bao_addr: None,
            vault_addr: None,
            openbao_mount: None,
            openbao_skip_verify: None,
            sweeproute_remote_patch_pubkey_hex: None,
            secret_backup_passphrase_file: None,
            secret_backup_age_recipient: None,
            secret_backup_age_identity_file: None,
            fiat_webhook_secret_ref: None,
            email_provider_secret_ref: None,
            mainnet_enabled: None,
            base_mainnet_token: None,
            bsc_mainnet_token: None,
            platform_safe_collector: None,
            platform_treasury_safe: None,
            shopify_client_id: None,
            shopify_client_secret_ref: None,
            shopify_redirect_uri: None,
            shopify_scopes: None,
            shopify_api_base_url: None,
            gmail_oauth_client_id: None,
            gmail_oauth_client_secret_ref: None,
            gmail_oauth_redirect_uri: None,
            gmail_api_base_url: None,
            gmail_poll_secs: None,
            onramp_provider: None,
            onramp_api_key_ref: None,
            onramp_webhook_secret_ref: None,
            onramp_api_base_url: None,
            onramp_fee_bearer: None,
            onramp_referrer_domain: None,
        }
    }
}

/// Accept a TOML boolean or a string; true only for exact `true`.
fn exact_true<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Bool(bool),
        Text(String),
    }
    Ok(match Raw::deserialize(deserializer)? {
        Raw::Bool(value) => value,
        Raw::Text(value) => value == "true",
    })
}

fn trimmed(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Blank becomes unset; a non-blank value keeps its exact bytes.
fn non_blank(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

/// The legacy parse-or-default over a raw value, unchanged.
fn env_number_or_value<T: std::str::FromStr>(raw: Option<String>, default: T) -> T {
    raw.and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// The legacy exact-`true` test over a raw value, unchanged.
fn env_bool_true_value(raw: Option<String>) -> bool {
    raw.is_some_and(|v| v == "true")
}

fn env_non_empty_value(raw: Option<String>) -> Option<String> {
    raw.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// The module's own environment reader, used only for the
/// bootstrap reads named in the module documentation.
fn env_non_empty(key: &str) -> Option<String> {
    env_non_empty_value(std::env::var(key).ok())
}

/// Bootstrap read: the one-time `SETUP_TOKEN` setup credential.
/// It is a secret value, and this struct refuses plaintext secret
/// fields by design, so `main` imports it once through here.
pub fn legacy_setup_token() -> Option<String> {
    env_non_empty("SETUP_TOKEN")
}

static SETTINGS: OnceLock<Config> = OnceLock::new();

/// Install the process snapshot. Called by `main` with the strict
/// [`Config::load`] result before any worker or provider starts;
/// the first install wins.
pub fn init(config: Config) {
    let _ = SETTINGS.set(config);
}

/// The process settings snapshot. Production always installs it
/// through [`init`] from the strict load first; the lazy fallback
/// (load, else defaults) exists so unit tests and operator tools
/// can call consumers without a full startup.
pub fn settings() -> &'static Config {
    SETTINGS.get_or_init(|| Config::load().unwrap_or_default())
}

impl Config {
    /// Load from `CONFIG_FILE` (optional TOML) overridden by env.
    /// An explicitly named file that is missing or invalid fails.
    pub fn load() -> Result<Self, String> {
        let mut figment = Figment::new();
        if let Some(path) = env_non_empty("CONFIG_FILE") {
            figment = figment.merge(Toml::file(path).required(true));
        }
        // Two environment providers with disjoint key sets. The raw
        // provider keeps every value the exact string the deployment
        // set, untrimmed: Figment's default parser would reinterpret
        // digit-only or `true` values and fail startup.
        let raw_keys: Vec<&str> = ENV_KEYS
            .iter()
            .copied()
            .filter(|key| !STRICT_ENV_KEYS.contains(key))
            .collect();
        figment = figment.merge(Env::raw().only(STRICT_ENV_KEYS));
        figment = figment.merge(
            Env::raw()
                .parser(|value: &str| value.to_owned().into())
                .only(&raw_keys),
        );
        Self::from_figment(figment)
    }

    fn from_figment(figment: Figment) -> Result<Self, String> {
        let mut cfg: Self = figment
            .extract()
            .map_err(|e| format!("invalid configuration: {e}"))?;
        cfg.normalize();
        cfg.validate()?;
        Ok(cfg)
    }

    fn normalize(&mut self) {
        self.chain_proof_refresh_secs = self.chain_proof_refresh_secs.clamp(30, 3600);
        self.signed_config_sync_secs = self.signed_config_sync_secs.clamp(30, 3600);
        self.allowed_origin = trimmed(self.allowed_origin.take());
        self.cloud_control_plane_urls = trimmed(self.cloud_control_plane_urls.take());
        self.init_code_hash = trimmed(self.init_code_hash.take());
        self.bsc_testnet_usdt = trimmed(self.bsc_testnet_usdt.take());
        self.base_factory = trimmed(self.base_factory.take());
        self.base_sepolia_factory = trimmed(self.base_sepolia_factory.take());
        self.bsc_factory = trimmed(self.bsc_factory.take());
        self.bsc_testnet_factory = trimmed(self.bsc_testnet_factory.take());
        self.setup_token_ref = trimmed(self.setup_token_ref.take());
        self.sweeproute_disabled_modules = self.sweeproute_disabled_modules.trim().to_string();
        self.sweeproute_enabled_modules = self.sweeproute_enabled_modules.trim().to_string();
        // Fields whose legacy readers trimmed (directly or through
        // the shared non-empty reader) are trimmed here, once.
        self.data_dir = trimmed(self.data_dir.take());
        self.secret_dir = trimmed(self.secret_dir.take());
        self.signed_config_cache_path = trimmed(self.signed_config_cache_path.take());
        self.operator_id = trimmed(self.operator_id.take());
        self.cloud_config_key_id = trimmed(self.cloud_config_key_id.take());
        self.cloud_config_public_key_hex = trimmed(self.cloud_config_public_key_hex.take());
        self.operator_key_id = trimmed(self.operator_key_id.take());
        self.operator_key_secret_ref = trimmed(self.operator_key_secret_ref.take());
        self.operator_max_platform_flat_micros =
            trimmed(self.operator_max_platform_flat_micros.take());
        self.operator_max_platform_bps = trimmed(self.operator_max_platform_bps.take());
        self.operator_collector_min_notice_secs =
            trimmed(self.operator_collector_min_notice_secs.take());
        self.operator_collector_veto = trimmed(self.operator_collector_veto.take());
        self.platform_collector_8453 = trimmed(self.platform_collector_8453.take());
        self.platform_collector_84532 = trimmed(self.platform_collector_84532.take());
        self.platform_collector_56 = trimmed(self.platform_collector_56.take());
        self.platform_collector_97 = trimmed(self.platform_collector_97.take());
        self.relayer_url = trimmed(self.relayer_url.take());
        self.relayer_address = trimmed(self.relayer_address.take());
        self.backup_dir = trimmed(self.backup_dir.take());
        self.secret_backup_passphrase_file = trimmed(self.secret_backup_passphrase_file.take());
        self.secret_backup_age_recipient = trimmed(self.secret_backup_age_recipient.take());
        self.secret_backup_age_identity_file = trimmed(self.secret_backup_age_identity_file.take());
        self.fiat_webhook_secret_ref = trimmed(self.fiat_webhook_secret_ref.take());
        self.email_provider_secret_ref = trimmed(self.email_provider_secret_ref.take());
        self.base_mainnet_token = trimmed(self.base_mainnet_token.take());
        self.bsc_mainnet_token = trimmed(self.bsc_mainnet_token.take());
        self.platform_safe_collector = trimmed(self.platform_safe_collector.take());
        self.platform_treasury_safe = trimmed(self.platform_treasury_safe.take());
        // Raw exact-`true` opt-in: re-assigned untouched, like the
        // other raw opt-ins; the accessor owns the comparison.
        self.mainnet_enabled = self.mainnet_enabled.take();
        self.shopify_client_id = trimmed(self.shopify_client_id.take());
        self.shopify_client_secret_ref = trimmed(self.shopify_client_secret_ref.take());
        self.shopify_redirect_uri = trimmed(self.shopify_redirect_uri.take());
        self.shopify_scopes = trimmed(self.shopify_scopes.take());
        self.shopify_api_base_url = trimmed(self.shopify_api_base_url.take());
        self.gmail_oauth_client_id = trimmed(self.gmail_oauth_client_id.take());
        self.gmail_oauth_client_secret_ref = trimmed(self.gmail_oauth_client_secret_ref.take());
        self.gmail_oauth_redirect_uri = trimmed(self.gmail_oauth_redirect_uri.take());
        self.gmail_api_base_url = trimmed(self.gmail_api_base_url.take());
        self.onramp_provider = trimmed(self.onramp_provider.take());
        self.onramp_api_key_ref = trimmed(self.onramp_api_key_ref.take());
        self.onramp_webhook_secret_ref = trimmed(self.onramp_webhook_secret_ref.take());
        self.onramp_api_base_url = trimmed(self.onramp_api_base_url.take());
        self.onramp_referrer_domain = trimmed(self.onramp_referrer_domain.take());
        // Blank becomes unset; the value itself is not trimmed.
        self.otlp_endpoint = non_blank(self.otlp_endpoint.take());
        self.sentry_dsn = non_blank(self.sentry_dsn.take());
        // Raw fields whose only readers sit behind default-off
        // features are re-assigned untouched (their accessors own
        // the exact legacy bytes); this keeps every field read in
        // every build without changing any value.
        self.telemetry_enabled = self.telemetry_enabled.take();
        self.openbao_addr = self.openbao_addr.take();
        self.bao_addr = self.bao_addr.take();
        self.vault_addr = self.vault_addr.take();
        self.openbao_mount = self.openbao_mount.take();
        self.openbao_skip_verify = self.openbao_skip_verify.take();
        self.sweeproute_remote_patch_pubkey_hex = self.sweeproute_remote_patch_pubkey_hex.take();
        // Raw field whose only reader sits behind the default-off
        // `fiat-gmail` feature: re-assigned untouched, its
        // accessor owns the parsing, like the other raw fields.
        self.gmail_poll_secs = self.gmail_poll_secs.take();
        // Raw field whose only reader sits behind the default-off
        // `onramp-embed` feature: re-assigned untouched, its
        // accessor owns the parsing, like the other raw fields.
        self.onramp_fee_bearer = self.onramp_fee_bearer.take();
    }

    fn validate(&self) -> Result<(), String> {
        if let Some(reference) = &self.setup_token_ref {
            // Name the field only; never echo the rejected value.
            crate::secrets::SecretRef::parse(reference)
                .map_err(|_| "SETUP_TOKEN_REF is not a valid secret reference".to_string())?;
        }
        if let Some(reference) = &self.email_provider_secret_ref {
            crate::secrets::SecretRef::parse(reference).map_err(|_| {
                "EMAIL_PROVIDER_SECRET_REF is not a valid secret reference".to_string()
            })?;
        }
        if let Some(reference) = &self.shopify_client_secret_ref {
            crate::secrets::SecretRef::parse(reference).map_err(|_| {
                "SHOPIFY_CLIENT_SECRET_REF is not a valid secret reference".to_string()
            })?;
        }
        if let Some(reference) = &self.gmail_oauth_client_secret_ref {
            crate::secrets::SecretRef::parse(reference).map_err(|_| {
                "GMAIL_OAUTH_CLIENT_SECRET_REF is not a valid secret reference".to_string()
            })?;
        }
        if let Some(reference) = &self.onramp_api_key_ref {
            crate::secrets::SecretRef::parse(reference)
                .map_err(|_| "ONRAMP_API_KEY_REF is not a valid secret reference".to_string())?;
        }
        if let Some(reference) = &self.onramp_webhook_secret_ref {
            crate::secrets::SecretRef::parse(reference).map_err(|_| {
                "ONRAMP_WEBHOOK_SECRET_REF is not a valid secret reference".to_string()
            })?;
        }
        self.validate_mainnet_fields()?;
        self.validate_bsc_testnet_fields()
    }

    // Typed accessors: each owns the default, clamp and fallback
    // its legacy call-site reader applied, so consumers read a
    // finished value and never re-implement parsing.

    /// `ALERT_CHECK_SECS`: default 300, clamped to 30..=3600.
    pub fn alert_check_secs(&self) -> u64 {
        env_number_or_value(self.alert_check_secs.clone(), 300).clamp(30, 3600)
    }

    /// `STUCK_SWEEP_ALERT_SECS`: default 3600, no clamp.
    pub fn stuck_sweep_alert_secs(&self) -> i64 {
        env_number_or_value(self.stuck_sweep_alert_secs.clone(), 3600)
    }

    /// `BACKUP_MAX_AGE_SECS`: default 26 hours, clamped to
    /// 3600..=7 days.
    pub fn backup_max_age_secs(&self) -> u64 {
        env_number_or_value(self.backup_max_age_secs.clone(), 26 * 3600).clamp(3600, 7 * 86_400)
    }

    /// `BACKUP_CHECK_SECS`: default 3600, clamped to 60..=86400.
    pub fn backup_check_secs(&self) -> u64 {
        env_number_or_value(self.backup_check_secs.clone(), 3600).clamp(60, 86_400)
    }

    /// `GMAIL_POLL_SECS`: default 60, clamped to 15..=3600.
    /// Poll interval for the Gmail alert channel (packet G2).
    #[cfg_attr(not(feature = "fiat-gmail"), allow(dead_code))]
    pub fn gmail_poll_secs(&self) -> u64 {
        env_number_or_value(self.gmail_poll_secs.clone(), 60).clamp(15, 3600)
    }

    /// `WATCHER_POLL_SECS`: default 10, clamped to 3..=300.
    pub fn watcher_poll_secs(&self) -> u64 {
        env_number_or_value(self.watcher_poll_secs.clone(), 10).clamp(3, 300)
    }

    /// `WATCHER_INITIAL_LOOKBACK_BLOCKS`: default 2000, no clamp.
    pub fn watcher_initial_lookback_blocks(&self) -> u64 {
        env_number_or_value(self.watcher_initial_lookback_blocks.clone(), 2000)
    }

    /// `WATCHER_START_BLOCK_<chainId>`: parsed-or-none, untrimmed,
    /// for the four chains a factory can be configured for.
    pub fn watcher_start_block(&self, chain_id: u64) -> Option<u64> {
        let raw = match chain_id {
            8453 => &self.watcher_start_block_8453,
            84532 => &self.watcher_start_block_84532,
            56 => &self.watcher_start_block_56,
            97 => &self.watcher_start_block_97,
            _ => return None,
        };
        raw.as_ref().and_then(|v| v.parse().ok())
    }

    /// `SWEEPER_INTERVAL_SECS`: default 60, clamped to 10..=3600.
    pub fn sweeper_interval_secs(&self) -> u64 {
        env_number_or_value(self.sweeper_interval_secs.clone(), 60).clamp(10, 3600)
    }

    /// `SWEEP_STUCK_ALERT_SECS`: default 900, minimum 60.
    pub fn sweep_stuck_alert_secs(&self) -> i64 {
        env_number_or_value(self.sweep_stuck_alert_secs.clone(), 900).max(60)
    }

    /// `SWEEP_RECONCILE`: enabled unless the value is exactly `0`
    /// (after the legacy reader's trim).
    pub fn sweep_reconcile_enabled(&self) -> bool {
        env_non_empty_value(self.sweep_reconcile.clone()).as_deref() != Some("0")
    }

    /// `SWEEP_RECONCILE_AFTER_SECS`: default is the stuck-alert
    /// threshold, minimum 60.
    pub fn sweep_reconcile_after_secs(&self) -> i64 {
        env_number_or_value(
            self.sweep_reconcile_after_secs.clone(),
            self.sweep_stuck_alert_secs(),
        )
        .max(60)
    }

    /// `RELAYER_MIN_GAS_WEI`: the legacy reader trimmed, then
    /// parsed-or-defaulted to 0.001 ETH in wei.
    pub fn relayer_min_gas_wei(&self) -> u128 {
        self.relayer_min_gas_wei
            .as_deref()
            .map(str::trim)
            .and_then(|v| v.parse().ok())
            .unwrap_or(1_000_000_000_000_000)
    }

    /// `WEBHOOK_POLL_SECS`: default 5, clamped to 2..=120.
    pub fn webhook_poll_secs(&self) -> u64 {
        env_number_or_value(self.webhook_poll_secs.clone(), 5).clamp(2, 120)
    }

    /// `SWEEP_RECONCILE_LOOKBACK_BLOCKS`: default 50000, clamped
    /// to 1000..=500000.
    pub fn sweep_reconcile_lookback_blocks(&self) -> u64 {
        env_number_or_value(self.sweep_reconcile_lookback_blocks.clone(), 50_000)
            .clamp(1_000, 500_000)
    }

    /// `BASE_CONFIRMATIONS`: default 6, minimum 1.
    pub fn base_confirmations(&self) -> u64 {
        env_number_or_value(self.base_confirmations.clone(), 6).max(1)
    }

    /// `BASE_SEPOLIA_CONFIRMATIONS`: default 2, minimum 1.
    pub fn base_sepolia_confirmations(&self) -> u64 {
        env_number_or_value(self.base_sepolia_confirmations.clone(), 2).max(1)
    }

    /// `BSC_CONFIRMATIONS`: default 12, minimum 1.
    pub fn bsc_confirmations(&self) -> u64 {
        env_number_or_value(self.bsc_confirmations.clone(), 12).max(1)
    }

    /// `BSC_TESTNET_CONFIRMATIONS`: default 3, minimum 1.
    pub fn bsc_testnet_confirmations(&self) -> u64 {
        env_number_or_value(self.bsc_testnet_confirmations.clone(), 3).max(1)
    }

    /// `COOKIE_SECURE`: exact `true` only, untrimmed.
    pub fn cookie_secure(&self) -> bool {
        env_bool_true_value(self.cookie_secure.clone())
    }

    /// `ALLOW_INSECURE_HTTP_WEBHOOKS`: exact `true` only, untrimmed.
    pub fn allow_insecure_http_webhooks(&self) -> bool {
        env_bool_true_value(self.allow_insecure_http_webhooks.clone())
    }

    /// `TELEMETRY_ENABLED`: exact `true` only, untrimmed.
    #[cfg_attr(not(feature = "observability"), allow(dead_code))]
    pub fn telemetry_enabled(&self) -> bool {
        env_bool_true_value(self.telemetry_enabled.clone())
    }

    /// OpenBao address: `OPENBAO_ADDR`, else `BAO_ADDR`, else
    /// `VAULT_ADDR` — the legacy fallback chain, in order. A
    /// present-but-empty value stops the chain, as before.
    #[cfg_attr(not(feature = "secret-openbao"), allow(dead_code))]
    pub fn openbao_address(&self) -> Option<String> {
        self.openbao_addr
            .clone()
            .or_else(|| self.bao_addr.clone())
            .or_else(|| self.vault_addr.clone())
    }

    /// `PLATFORM_COLLECTOR_<chainId>` for the four chains a
    /// factory can be configured for.
    pub fn platform_collector(&self, chain_id: u64) -> Option<String> {
        match chain_id {
            8453 => self.platform_collector_8453.clone(),
            84532 => self.platform_collector_84532.clone(),
            56 => self.platform_collector_56.clone(),
            97 => self.platform_collector_97.clone(),
            _ => None,
        }
    }
}

mod bsc_testnet;
mod mainnet;
mod plan;

#[cfg(test)]
pub use plan::plan_diff;

#[cfg(test)]
mod tests;
