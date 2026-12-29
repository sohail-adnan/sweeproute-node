//! Typed accessors for the alert, backup and watcher
//! intervals: each owns the default, clamp and fallback its
//! legacy call-site reader applied, so consumers read a
//! finished value and never re-implement parsing. Split out of
//! `config.rs` for the file line cap, following the
//! `config::mainnet` / `config::bsc_testnet` split pattern.

use super::{env_number_or_value, Config};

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
}
