//! Typed accessors for the alert, backup, watcher and
//! off-ramp values: each owns the default, clamp and fallback its
//! legacy call-site reader applied, so consumers read a
//! finished value and never re-implement parsing. Split out of
//! `config.rs` for the file line cap, following the
//! `config::mainnet` / `config::bsc_testnet` split pattern.

use super::{env_bool_true_value, env_number_or_value, Config};

impl Config {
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

    /// `OFFRAMP_DAILY_CAP_MINOR`: the per-merchant daily cap on one-click
    /// conversions, in token minor units. Unset or non-positive means no
    /// config cap (a per-connection cap can still apply); the lower wins.
    #[cfg_attr(not(feature = "offramp"), allow(dead_code))]
    pub fn offramp_daily_cap_minor(&self) -> Option<i64> {
        let raw: i64 = env_number_or_value(self.offramp_daily_cap_minor.clone(), 0);
        (raw > 0).then_some(raw)
    }

    /// `OFFRAMP_CHANGE_COOLING_SECS`: cooling period after a second member
    /// approves a merchant's bank or key change, default 86400 (24h),
    /// clamped to 0..=604800 (7 days).
    #[cfg_attr(not(feature = "offramp"), allow(dead_code))]
    pub fn offramp_change_cooling_secs(&self) -> u64 {
        env_number_or_value(self.offramp_change_cooling_secs.clone(), 86_400).clamp(0, 604_800)
    }

    /// `BLACKLIST_CHECK_SECS`: default 300, clamped to 30..=3600.
    /// Check interval for the issuer blacklist monitor
    /// (feature `blacklist-monitor`).
    #[cfg_attr(not(feature = "blacklist-monitor"), allow(dead_code))]
    pub fn blacklist_check_secs(&self) -> u64 {
        env_number_or_value(self.blacklist_check_secs.clone(), 300).clamp(30, 3600)
    }

    /// `BLACKLIST_AUTO_PAUSE`: exact `true` only, default OFF.
    /// When on, the blacklist monitor pauses the affected
    /// party's new invoices itself on a detection; when off,
    /// the pause is the operator's one-step action on the
    /// alert (FREEZE-PLAYBOOK Layer E, step 2).
    #[cfg_attr(not(feature = "blacklist-monitor"), allow(dead_code))]
    pub fn blacklist_auto_pause(&self) -> bool {
        env_bool_true_value(self.blacklist_auto_pause.clone())
    }

    /// `FEE_SWEEP_ENABLED`: exact `true` only, default OFF
    /// (C46). The fee auto-sweep tick moves real funds, so it
    /// starts only on the operator's explicit opt-in, and even
    /// then only when a production sweeper is available (see
    /// `crate::fee_sweep_wiring`).
    #[cfg_attr(not(feature = "wallet-registry"), allow(dead_code))]
    pub fn fee_sweep_enabled(&self) -> bool {
        env_bool_true_value(self.fee_sweep_enabled.clone())
    }

    /// `FEE_SWEEP_INTERVAL_SECS`: default 60 (the design's
    /// one-minute timer in `docs/fee-auto-sweep.md`), clamped
    /// to 10..=3600 like the sweeper interval.
    #[cfg_attr(not(feature = "wallet-registry"), allow(dead_code))]
    pub fn fee_sweep_interval_secs(&self) -> u64 {
        env_number_or_value(self.fee_sweep_interval_secs.clone(), 60).clamp(10, 3600)
    }

    /// Per-region fiat rail switches (C42): the local fallback
    /// for one region's cloud-controlled switch, consulted only
    /// before the first signed config arrives. Exact `true` is
    /// on, exact `false` is off; anything else or absent is
    /// undecided (`None`) and core's resolution default applies.
    #[cfg_attr(not(feature = "fiat"), allow(dead_code))]
    pub fn fiat_region_local(
        &self,
        region: sweeproute_core::signedconfig::RailRegion,
    ) -> Option<bool> {
        use sweeproute_core::signedconfig::RailRegion;
        let raw = match region {
            RailRegion::Upi => &self.fiat_region_upi,
            RailRegion::Sepa => &self.fiat_region_sepa,
            RailRegion::Khqr => &self.fiat_region_khqr,
            RailRegion::Europe => &self.fiat_region_europe,
            RailRegion::Spei => &self.fiat_region_spei,
            RailRegion::Egypt => &self.fiat_region_egypt,
            RailRegion::Gulf => &self.fiat_region_gulf,
            RailRegion::PromptPay => &self.fiat_region_promptpay,
            RailRegion::VietQr => &self.fiat_region_vietqr,
            RailRegion::PayNow => &self.fiat_region_paynow,
            RailRegion::DuitNow => &self.fiat_region_duitnow,
            RailRegion::QrPh => &self.fiat_region_qrph,
            RailRegion::Qris => &self.fiat_region_qris,
        };
        match raw.as_deref() {
            Some("true") => Some(true),
            Some("false") => Some(false),
            _ => None,
        }
    }

    /// `CREATION_WAIT_MAX_SECS`: default 20, clamped to 0..=60.
    /// How long an API-key invoice creation may wait for the next
    /// creation-limiter window slot before it is refused with a
    /// `Retry-After` header (clause C43; the 20-second cap was
    /// approved on 2027-01-01). Zero disables waiting:
    /// creations then refuse at once, as before this packet.
    pub fn creation_wait_max_secs(&self) -> u64 {
        env_number_or_value(self.creation_wait_max_secs.clone(), 20).clamp(0, 60)
    }

    /// `CREATION_WAIT_PER_KEY_CAP`: default 100, clamped to
    /// 1..=10_000. Most creations that may wait for one API key at
    /// once (clause C43); past the cap a creation refuses at once.
    pub fn creation_wait_per_key_cap(&self) -> usize {
        env_number_or_value(self.creation_wait_per_key_cap.clone(), 100).clamp(1, 10_000) as usize
    }

    /// `CREATION_WAIT_GLOBAL_CAP`: default 1000, clamped to
    /// 1..=100_000. Most creations that may wait across all API keys
    /// at once (clause C43); past the cap a creation refuses at once.
    pub fn creation_wait_global_cap(&self) -> usize {
        env_number_or_value(self.creation_wait_global_cap.clone(), 1000).clamp(1, 100_000) as usize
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

    /// OpenBao token: `OPENBAO_TOKEN`, else `BAO_TOKEN`, else
    /// `VAULT_TOKEN` — the legacy fallback chain, in order. A
    /// present-but-empty value stops the chain, as before.
    /// Read directly from the process environment (never stored in
    /// `Config`) because it is a credential value.
    #[cfg_attr(not(feature = "secret-openbao"), allow(dead_code))]
    pub fn openbao_token(&self) -> Option<String> {
        super::env_var("OPENBAO_TOKEN")
            .or_else(|| super::env_var("BAO_TOKEN"))
            .or_else(|| super::env_var("VAULT_TOKEN"))
    }

    /// `SECRET_PROVIDER`: raw selection string (`encrypted-file` or
    /// `openbao`, validated by `secrets::validate_provider_selection`).
    pub fn secret_provider(&self) -> Option<&str> {
        self.secret_provider.as_deref()
    }

    /// Read an environment variable by name at runtime without storing
    /// it in `Config` (used by the secret manager for master keys and
    /// by-name secret resolution).
    pub fn env_value(&self, name: &str) -> Option<String> {
        super::env_var(name)
    }

    /// Read the `{name}_REF` environment indirection for a secret
    /// variable, returning `None` if unset or blank.
    pub fn env_ref_value(&self, name: &str) -> Option<String> {
        super::env_var(&format!("{name}_REF")).filter(|v| !v.trim().is_empty())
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
}
