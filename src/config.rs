//! Typed startup configuration, loaded with Figment.
//!
//! Sources, highest precedence first: environment, then the optional
//! TOML file named by `CONFIG_FILE`, then the defaults below.
//! Figment `merge` prefers later providers (docs.rs/figment), so the
//! file is merged first and the environment second.
//!
//! Strict secret rule: this struct has no plaintext secret fields.
//! `#[serde(deny_unknown_fields)]` makes a plaintext key in the file
//! (for example `session_secret = "..."`) a load error, and the one
//! secret field, `setup_token_ref`, must be a valid
//! `secret://file/<name>` reference (see `crate::secrets::SecretRef`).
//! Other credentials stay with `secrets::env_secret`, which already
//! strict-parses its own `*_REF` variables; they are not duplicated
//! here. The legacy plaintext `SETUP_TOKEN` environment import in
//! `main` is unchanged.
//!
//! Only fields consumed by startup live here. Module-local settings
//! (RPC lists, signed-config pins, worker intervals) keep their
//! existing single owners and are not copied into this struct.

use figment::{
    providers::{Env, Format, Toml},
    Figment,
};
use serde::Deserialize;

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

impl Config {
    /// Load from `CONFIG_FILE` (optional TOML) overridden by env.
    /// An explicitly named file that is missing or invalid fails.
    pub fn load() -> Result<Self, String> {
        let mut figment = Figment::new();
        if let Some(path) = crate::env_non_empty("CONFIG_FILE") {
            figment = figment.merge(Toml::file(path).required(true));
        }
        Self::from_figment(figment.merge(Env::raw().only(ENV_KEYS)))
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
    }

    fn validate(&self) -> Result<(), String> {
        if let Some(reference) = &self.setup_token_ref {
            // Name the field only; never echo the rejected value.
            crate::secrets::SecretRef::parse(reference)
                .map_err(|_| "SETUP_TOKEN_REF is not a valid secret reference".to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_toml(text: &str) -> Result<Config, String> {
        Config::from_figment(Figment::from(Toml::string(text)))
    }

    #[test]
    fn defaults_match_previous_hand_rolled_values() {
        let cfg = from_toml("").unwrap();
        assert_eq!(cfg.port, 8080);
        assert_eq!(cfg.secret_rotation_max_age_days, 90);
        assert_eq!(cfg.chain_proof_refresh_secs, 300);
        assert_eq!(cfg.signed_config_sync_secs, 300);
        assert!(!cfg.allow_dev_defaults);
        assert_eq!(cfg.allowed_origin, None);
    }

    #[test]
    fn file_values_trim_clamp_and_empty_becomes_none() {
        let cfg = from_toml(
            "port = 9000\nallowed_origin = \"  https://example.test  \"\n\
             chain_proof_refresh_secs = 10\nsigned_config_sync_secs = 9999\n\
             cloud_control_plane_urls = \"   \"\n",
        )
        .unwrap();
        assert_eq!(cfg.port, 9000);
        assert_eq!(cfg.allowed_origin.as_deref(), Some("https://example.test"));
        assert_eq!(cfg.chain_proof_refresh_secs, 30);
        assert_eq!(cfg.signed_config_sync_secs, 3600);
        assert_eq!(cfg.cloud_control_plane_urls, None);
    }

    #[test]
    fn env_overrides_file() {
        figment::Jail::expect_with(|jail| {
            jail.create_file("config.toml", "port = 9000\nallowed_origin = \"file\"\n")?;
            jail.set_env("PORT", "9100");
            let cfg = Config::from_figment(
                Figment::new()
                    .merge(Toml::file("config.toml").required(true))
                    .merge(Env::raw().only(ENV_KEYS)),
            )
            .unwrap();
            assert_eq!(cfg.port, 9100);
            assert_eq!(cfg.allowed_origin.as_deref(), Some("file"));
            Ok(())
        });
    }

    #[test]
    fn allow_dev_defaults_only_exact_true() {
        assert!(
            from_toml("allow_dev_defaults = true")
                .unwrap()
                .allow_dev_defaults
        );
        assert!(
            from_toml("allow_dev_defaults = \"true\"")
                .unwrap()
                .allow_dev_defaults
        );
        assert!(
            !from_toml("allow_dev_defaults = \"True\"")
                .unwrap()
                .allow_dev_defaults
        );
        assert!(
            !from_toml("allow_dev_defaults = \"1\"")
                .unwrap()
                .allow_dev_defaults
        );
    }

    #[test]
    fn plaintext_secret_key_in_file_is_refused_without_echo() {
        let err = from_toml("session_secret = \"do-not-echo-me\"").unwrap_err();
        assert!(!err.contains("do-not-echo-me"), "error echoed value: {err}");
    }

    #[test]
    fn plaintext_setup_token_ref_is_refused_without_echo() {
        let err = from_toml("setup_token_ref = \"plain-token-value\"").unwrap_err();
        assert!(err.contains("SETUP_TOKEN_REF"));
        assert!(!err.contains("plain-token-value"));
        let ok = from_toml("setup_token_ref = \"secret://file/setup_token\"").unwrap();
        assert_eq!(
            ok.setup_token_ref.as_deref(),
            Some("secret://file/setup_token")
        );
    }

    #[test]
    fn invalid_number_fails_closed() {
        assert!(from_toml("port = \"not-a-port\"").is_err());
    }
}
