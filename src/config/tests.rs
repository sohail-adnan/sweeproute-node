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

// The legacy raw-value helpers, moved here with the readers that
// used them (they were tested in `main` before the move).

#[test]
fn env_non_empty_trims_and_rejects_blank() {
    assert_eq!(env_non_empty_value(None), None);
    assert_eq!(env_non_empty_value(Some("   ".to_string())), None);
    assert_eq!(
        env_non_empty_value(Some("  value  ".to_string())),
        Some("value".to_string())
    );
}

#[test]
fn env_number_or_parses_or_falls_back() {
    assert_eq!(env_number_or_value::<u64>(None, 60), 60);
    assert_eq!(
        env_number_or_value::<u64>(Some("not-a-number".to_string()), 60),
        60
    );
    assert_eq!(env_number_or_value::<u64>(Some("42".to_string()), 60), 42);
    assert_eq!(env_number_or_value::<i64>(Some("-5".to_string()), 900), -5);
}

#[test]
fn env_bool_true_only_exact_true() {
    assert!(!env_bool_true_value(None));
    assert!(env_bool_true_value(Some("true".to_string())));
    assert!(!env_bool_true_value(Some("True".to_string())));
    assert!(!env_bool_true_value(Some(" true".to_string())));
    assert!(!env_bool_true_value(Some("1".to_string())));
    assert!(!env_bool_true_value(Some("false".to_string())));
}

// Centralization proofs: a setting declared once here reaches its
// consumer through the typed accessor, from the environment and
// from the file, and changing the deployment value changes what
// the consumer sees with no code change.

#[test]
fn accessor_defaults_match_legacy_call_sites() {
    let cfg = Config::default();
    assert_eq!(cfg.relayer_min_gas_wei(), 1_000_000_000_000_000);
    assert_eq!(cfg.alert_check_secs(), 300);
    assert_eq!(cfg.stuck_sweep_alert_secs(), 3600);
    assert_eq!(cfg.backup_max_age_secs(), 26 * 3600);
    assert_eq!(cfg.backup_check_secs(), 3600);
    assert_eq!(cfg.watcher_poll_secs(), 10);
    assert_eq!(cfg.watcher_initial_lookback_blocks(), 2000);
    assert_eq!(cfg.sweeper_interval_secs(), 60);
    assert_eq!(cfg.sweep_stuck_alert_secs(), 900);
    assert!(cfg.sweep_reconcile_enabled());
    assert_eq!(cfg.sweep_reconcile_after_secs(), 900);
    assert_eq!(cfg.webhook_poll_secs(), 5);
    assert_eq!(cfg.sweep_reconcile_lookback_blocks(), 50_000);
    assert_eq!(cfg.base_confirmations(), 6);
    assert_eq!(cfg.base_sepolia_confirmations(), 2);
    assert_eq!(cfg.bsc_confirmations(), 12);
    assert_eq!(cfg.bsc_testnet_confirmations(), 3);
    assert!(!cfg.cookie_secure());
    assert!(!cfg.allow_insecure_http_webhooks());
    assert_eq!(cfg.watcher_start_block(8453), None);
    assert_eq!(cfg.platform_collector(8453), None);
    assert_eq!(cfg.openbao_address(), None);
}

#[test]
fn relayer_gas_flows_from_env_through_central_load() {
    figment::Jail::expect_with(|jail| {
        jail.set_env("RELAYER_MIN_GAS_WEI", "12345");
        let cfg = Config::load().expect("load with env relayer gas");
        assert_eq!(cfg.relayer_min_gas_wei(), 12345);
        Ok(())
    });
}

#[test]
fn relayer_gas_value_change_is_picked_up_without_code_change() {
    // Same consumer accessor, two deployments: the second value
    // replaces the first with nothing but an environment change.
    figment::Jail::expect_with(|jail| {
        jail.set_env("RELAYER_MIN_GAS_WEI", "777");
        let cfg = Config::load().expect("load with changed relayer gas");
        assert_eq!(cfg.relayer_min_gas_wei(), 777);
        Ok(())
    });
    // An invalid value keeps the legacy parse-or-default fallback.
    figment::Jail::expect_with(|jail| {
        jail.set_env("RELAYER_MIN_GAS_WEI", "not-a-number");
        let cfg = Config::load().expect("load with invalid relayer gas");
        assert_eq!(cfg.relayer_min_gas_wei(), 1_000_000_000_000_000);
        Ok(())
    });
}

#[test]
fn relayer_gas_flows_from_file_and_env_overrides_it() {
    figment::Jail::expect_with(|jail| {
        jail.create_file("config.toml", "relayer_min_gas_wei = \"4242\"\n")?;
        jail.set_env("CONFIG_FILE", "config.toml");
        let cfg = Config::load().expect("load with file relayer gas");
        assert_eq!(cfg.relayer_min_gas_wei(), 4242);
        Ok(())
    });
    figment::Jail::expect_with(|jail| {
        jail.create_file("config.toml", "relayer_min_gas_wei = \"4242\"\n")?;
        jail.set_env("CONFIG_FILE", "config.toml");
        jail.set_env("RELAYER_MIN_GAS_WEI", "5555");
        let cfg = Config::load().expect("load with env over file");
        assert_eq!(cfg.relayer_min_gas_wei(), 5555);
        Ok(())
    });
}

#[test]
fn per_chain_settings_flow_through_typed_accessors() {
    figment::Jail::expect_with(|jail| {
        jail.set_env("WATCHER_START_BLOCK_8453", "42");
        jail.set_env("WATCHER_START_BLOCK_56", "not-a-block");
        jail.set_env(
            "PLATFORM_COLLECTOR_84532",
            "0x0000000000000000000000000000000000000001",
        );
        jail.set_env("BASE_CONFIRMATIONS", "9");
        jail.set_env("BSC_CONFIRMATIONS", "0");
        let cfg = Config::load().expect("load with per-chain settings");
        assert_eq!(cfg.watcher_start_block(8453), Some(42));
        assert_eq!(cfg.watcher_start_block(56), None);
        assert_eq!(cfg.watcher_start_block(97), None);
        assert_eq!(
            cfg.platform_collector(84532).as_deref(),
            Some("0x0000000000000000000000000000000000000001")
        );
        assert_eq!(cfg.platform_collector(8453), None);
        assert_eq!(cfg.base_confirmations(), 9);
        // The legacy minimum of 1 still applies.
        assert_eq!(cfg.bsc_confirmations(), 1);
        Ok(())
    });
}

#[test]
fn openbao_address_keeps_legacy_fallback_chain() {
    figment::Jail::expect_with(|jail| {
        jail.set_env("VAULT_ADDR", "https://vault.example");
        jail.set_env("BAO_ADDR", "https://bao.example");
        let cfg = Config::load().expect("load with bao fallbacks");
        assert_eq!(
            cfg.openbao_address().as_deref(),
            Some("https://bao.example")
        );
        Ok(())
    });
    figment::Jail::expect_with(|jail| {
        jail.set_env("OPENBAO_ADDR", "https://openbao.example");
        jail.set_env("BAO_ADDR", "https://bao.example");
        let cfg = Config::load().expect("load with openbao addr");
        assert_eq!(
            cfg.openbao_address().as_deref(),
            Some("https://openbao.example")
        );
        Ok(())
    });
}

#[test]
fn exact_true_opt_ins_keep_untrimmed_semantics() {
    figment::Jail::expect_with(|jail| {
        jail.set_env("COOKIE_SECURE", "true");
        jail.set_env("ALLOW_INSECURE_HTTP_WEBHOOKS", " true");
        let cfg = Config::load().expect("load with opt-ins");
        assert!(cfg.cookie_secure());
        // The legacy reader compared the untrimmed value, so a
        // padded `true` is still false.
        assert!(!cfg.allow_insecure_http_webhooks());
        Ok(())
    });
}

#[test]
fn c31_mainnet_factory_refused_without_enable_flag() {
    let cfg = from_toml("base_factory = \"0x1000000000000000000000000000000000000001\"").unwrap();
    let err = cfg.resolve_factories().unwrap_err();
    assert!(err.contains("MAINNET_ENABLED"), "unexpected refusal: {err}");
    assert!(err.contains("8453"), "refusal names the chain: {err}");
    // BSC mainnet is refused the same way.
    let cfg = from_toml("bsc_factory = \"0x1000000000000000000000000000000000000001\"").unwrap();
    let err = cfg.resolve_factories().unwrap_err();
    assert!(err.contains("MAINNET_ENABLED"), "unexpected refusal: {err}");
    // A zero mainnet factory is unconfigured, not a refusal.
    let cfg = from_toml("base_factory = \"0x0000000000000000000000000000000000000000\"").unwrap();
    assert!(cfg.resolve_factories().unwrap().is_empty());
    // Testnet-only configuration is unaffected by the flag.
    let cfg =
        from_toml("base_sepolia_factory = \"0x1000000000000000000000000000000000000001\"").unwrap();
    let factories = cfg.resolve_factories().unwrap();
    assert!(factories.contains_key(&84532));
    assert!(!factories.contains_key(&8453));
    assert!(!cfg.mainnet_enabled());
}

#[test]
fn c31_mainnet_factory_accepted_with_enable_flag() {
    let cfg = from_toml(
        "mainnet_enabled = \"true\"\n\
         base_factory = \"0x1000000000000000000000000000000000000001\"\n\
         bsc_factory = \"0x2000000000000000000000000000000000000002\"",
    )
    .unwrap();
    assert!(cfg.mainnet_enabled());
    let factories = cfg.resolve_factories().unwrap();
    assert!(factories.contains_key(&8453));
    assert!(factories.contains_key(&56));
    // Anything but exact `true` keeps the refusal.
    let cfg = from_toml(
        "mainnet_enabled = \"yes\"\n\
         base_factory = \"0x1000000000000000000000000000000000000001\"",
    )
    .unwrap();
    assert!(!cfg.mainnet_enabled());
    assert!(cfg.resolve_factories().is_err());
}

#[test]
fn c31_mainnet_token_pin_mismatch_refused() {
    use sweeproute_core::constants::{BASE_MAINNET_USDC, BSC_MAINNET_USDT};
    let ok = from_toml(&format!(
        "base_mainnet_token = \"{BASE_MAINNET_USDC}\"\nbsc_mainnet_token = \"{BSC_MAINNET_USDT}\""
    ))
    .unwrap();
    assert_eq!(ok.base_mainnet_token.as_deref(), Some(BASE_MAINNET_USDC));
    assert_eq!(ok.bsc_mainnet_token.as_deref(), Some(BSC_MAINNET_USDT));
    let err = from_toml("base_mainnet_token = \"0x1000000000000000000000000000000000000001\"")
        .unwrap_err();
    assert!(
        err.contains("BASE_MAINNET_TOKEN"),
        "unexpected error: {err}"
    );
    let err = from_toml("bsc_mainnet_token = \"not-an-address\"").unwrap_err();
    assert!(err.contains("BSC_MAINNET_TOKEN"), "unexpected error: {err}");
}

#[test]
fn c31_safe_addresses_validated() {
    let ok = from_toml(
        "platform_safe_collector = \" 0x1000000000000000000000000000000000000001 \"\n\
         platform_treasury_safe = \"0x2000000000000000000000000000000000000002\"",
    )
    .unwrap();
    assert_eq!(
        ok.platform_safe_collector.as_deref(),
        Some("0x1000000000000000000000000000000000000001")
    );
    assert_eq!(
        ok.platform_treasury_safe.as_deref(),
        Some("0x2000000000000000000000000000000000000002")
    );
    let err = from_toml("platform_safe_collector = \"0x123\"").unwrap_err();
    assert!(
        err.contains("PLATFORM_SAFE_COLLECTOR"),
        "unexpected error: {err}"
    );
    let err = from_toml("platform_treasury_safe = \"nope\"").unwrap_err();
    assert!(
        err.contains("PLATFORM_TREASURY_SAFE"),
        "unexpected error: {err}"
    );
}
