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
    assert_eq!(cfg.gmail_poll_secs(), 60);
    assert_eq!(cfg.watcher_poll_secs(), 10);
    assert_eq!(cfg.creation_wait_max_secs(), 20);
    assert_eq!(cfg.creation_wait_per_key_cap(), 100);
    assert_eq!(cfg.creation_wait_global_cap(), 1000);
    assert_eq!(cfg.watcher_initial_lookback_blocks(), 2000);
    assert_eq!(cfg.sweeper_interval_secs(), 60);
    assert!(!cfg.fee_sweep_enabled());
    assert_eq!(cfg.fee_sweep_interval_secs(), 60);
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

#[test]
fn c31_config_swap_only_configuration_differs() {
    use std::collections::{BTreeSet, HashMap};
    // Testnet-shaped boot: testnet factories and collectors set,
    // mainnet gate off, public testnet RPC hosts.
    let testnet = from_toml(&format!(
        "base_sepolia_factory = \"0x1000000000000000000000000000000000000001\"\n\
         bsc_testnet_factory = \"0x2000000000000000000000000000000000000002\"\n\
         platform_collector_84532 = \"0x3000000000000000000000000000000000000003\"\n\
         platform_collector_97 = \"0x3000000000000000000000000000000000000003\"\n\
         bsc_testnet_usdt = \"{}\"\n\
         relayer_url = \"https://relayer.example.test\"\n\
         relayer_address = \"0x6000000000000000000000000000000000000006\"",
        sweeproute_core::constants::BSC_TESTNET_USDT
    ))
    .unwrap();
    let testnet_endpoints: HashMap<u64, Vec<String>> = HashMap::from([
        (8453, vec!["https://mainnet.base.org".to_string()]),
        (84532, vec!["https://sepolia.base.org".to_string()]),
        (56, vec!["https://bsc-dataseed.binance.org".to_string()]),
        (
            97,
            vec!["https://data-seed-prebsc-1-s1.binance.org".to_string()],
        ),
    ]);
    // Mainnet-shaped boot: same binary, only configuration values
    // changed — the gate on, the fork-predicted mainnet factories
    // from the C31.E4 fork proof, the Safe addresses, and every RPC
    // endpoint pointed at the local forks.
    let mainnet = from_toml(
        "mainnet_enabled = \"true\"\n\
         base_factory = \"0x60265A5fC32Fd865EcdD00caeF33AD628B76c877\"\n\
         bsc_factory = \"0xB65e1f6c4ED62Cd0b096082A2a61303C20c52328\"\n\
         platform_collector_8453 = \"0x4000000000000000000000000000000000000004\"\n\
         platform_collector_56 = \"0x4000000000000000000000000000000000000004\"\n\
         platform_safe_collector = \"0x4000000000000000000000000000000000000004\"\n\
         platform_treasury_safe = \"0x5000000000000000000000000000000000000005\"\n\
         relayer_url = \"https://relayer.example.test\"\n\
         relayer_address = \"0x6000000000000000000000000000000000000006\"",
    )
    .unwrap();
    let fork_endpoints: HashMap<u64, Vec<String>> = HashMap::from([
        (8453, vec!["http://127.0.0.1:18548".to_string()]),
        (84532, vec!["http://127.0.0.1:18548".to_string()]),
        (56, vec!["http://127.0.0.1:18549".to_string()]),
        (97, vec!["http://127.0.0.1:18549".to_string()]),
    ]);
    let plan_testnet = testnet.effective_plan(&testnet_endpoints);
    let plan_mainnet = mainnet.effective_plan(&fork_endpoints);
    // Identical key sets: the swap introduces and removes nothing.
    assert_eq!(
        plan_testnet.keys().collect::<Vec<_>>(),
        plan_mainnet.keys().collect::<Vec<_>>()
    );
    // The differing keys are exactly the configuration swap list.
    let diff = plan_diff(&plan_testnet, &plan_mainnet);
    let changed: BTreeSet<&str> = diff
        .iter()
        .map(|line| line.split(':').next().unwrap())
        .collect();
    let mut expected: BTreeSet<&str> = BTreeSet::from([
        "mainnet_enabled",
        "platform_safe_collector",
        "platform_treasury_safe",
    ]);
    for prefix in ["chain_8453", "chain_56", "chain_84532", "chain_97"] {
        for field in [
            "state",
            "factory",
            "token",
            "token_decimals",
            "collector",
            "rpc_hosts",
        ] {
            expected.insert(match (prefix, field) {
                ("chain_8453", "state") => "chain_8453.state",
                ("chain_8453", "factory") => "chain_8453.factory",
                ("chain_8453", "token") => "chain_8453.token",
                ("chain_8453", "token_decimals") => "chain_8453.token_decimals",
                ("chain_8453", "collector") => "chain_8453.collector",
                ("chain_8453", "rpc_hosts") => "chain_8453.rpc_hosts",
                ("chain_56", "state") => "chain_56.state",
                ("chain_56", "factory") => "chain_56.factory",
                ("chain_56", "token") => "chain_56.token",
                ("chain_56", "token_decimals") => "chain_56.token_decimals",
                ("chain_56", "collector") => "chain_56.collector",
                ("chain_56", "rpc_hosts") => "chain_56.rpc_hosts",
                ("chain_84532", "state") => "chain_84532.state",
                ("chain_84532", "factory") => "chain_84532.factory",
                ("chain_84532", "token") => "chain_84532.token",
                ("chain_84532", "token_decimals") => "chain_84532.token_decimals",
                ("chain_84532", "collector") => "chain_84532.collector",
                ("chain_84532", "rpc_hosts") => "chain_84532.rpc_hosts",
                ("chain_97", "state") => "chain_97.state",
                ("chain_97", "factory") => "chain_97.factory",
                ("chain_97", "token") => "chain_97.token",
                ("chain_97", "token_decimals") => "chain_97.token_decimals",
                ("chain_97", "collector") => "chain_97.collector",
                ("chain_97", "rpc_hosts") => "chain_97.rpc_hosts",
                _ => unreachable!(),
            });
        }
    }
    assert_eq!(changed, expected, "full diff:\n{}", diff.join("\n"));
    // Everything else is identical: confirmation counts, watcher
    // start blocks, RPC variable names and the relayer identity do
    // not move in a configuration swap.
    assert_eq!(plan_testnet["chain_8453.confirmations"], "6");
    assert_eq!(
        plan_testnet["chain_8453.confirmations"],
        plan_mainnet["chain_8453.confirmations"]
    );
    assert_eq!(
        plan_testnet["relayer_url_host"],
        plan_mainnet["relayer_url_host"]
    );
    // The states tell the story of the swap.
    assert_eq!(plan_testnet["chain_8453.state"], "not-configured");
    assert_eq!(plan_mainnet["chain_8453.state"], "enabled");
    assert_eq!(plan_testnet["chain_84532.state"], "enabled");
    assert_eq!(plan_mainnet["chain_84532.state"], "not-configured");
    // The same mainnet shape with the gate off renders the refusal
    // state instead of enabled.
    let refused =
        from_toml("base_factory = \"0x60265A5fC32Fd865EcdD00caeF33AD628B76c877\"").unwrap();
    let plan_refused = refused.effective_plan(&fork_endpoints);
    assert_eq!(plan_refused["chain_8453.state"], "refused-mainnet-disabled");
    // Endpoint hosts never leak a full URL or a key: the fork URL's
    // port and path stay out, and only the host is rendered.
    assert_eq!(plan_mainnet["chain_8453.rpc_hosts"], "127.0.0.1");
    assert_eq!(plan_testnet["chain_84532.rpc_hosts"], "sepolia.base.org");
}

#[test]
fn c31_mainnet_runbook_covers_switch_steps() {
    let runbook = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/MAINNET-RUNBOOK.md"),
    )
    .unwrap();
    for marker in [
        "NOT EXECUTED",
        "MAINNET_ENABLED",
        "PLATFORM_SAFE_COLLECTOR",
        "PLATFORM_TREASURY_SAFE",
        "EXPECTED_FACTORY_ADDRESS",
        "EXPECTED_INIT_CODE_HASH",
        "MAINNET_DEPLOY_CONFIRM",
        "DEPLOY TO MAINNET",
        "RELAYER_MIN_GAS_WEI",
        "config-plan",
        "smoke test",
        "Rollback",
        "2-of-3",
        "3-of-5",
    ] {
        assert!(
            runbook.contains(marker),
            "MAINNET-RUNBOOK.md is missing the required step marker: {marker}"
        );
    }
}

#[test]
fn c32_bsc_testnet_factory_resolves_without_mainnet_flag() {
    // Chain 97 is a testnet: its factory resolves with the mainnet
    // gate unset, exactly like Base Sepolia, and the rotation
    // collector pin loads through the typed accessor.
    let cfg = from_toml(
        "bsc_testnet_factory = \"0x1000000000000000000000000000000000000097\"\n\
         platform_collector_97 = \"0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199\"",
    )
    .unwrap();
    assert!(!cfg.mainnet_enabled());
    let factories = cfg.resolve_factories().unwrap();
    assert!(factories.contains_key(&97));
    assert!(!factories.contains_key(&56));
    assert_eq!(
        cfg.platform_collector(97).as_deref(),
        Some("0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199")
    );
    assert_eq!(cfg.bsc_testnet_confirmations(), 3);
    // The mainnet gate is not weakened: a BSC mainnet factory in
    // the same shape is still refused without the flag.
    let mixed = from_toml(
        "bsc_testnet_factory = \"0x1000000000000000000000000000000000000097\"\n\
         bsc_factory = \"0x1000000000000000000000000000000000000056\"",
    )
    .unwrap();
    let err = mixed.resolve_factories().unwrap_err();
    assert!(err.contains("MAINNET_ENABLED"), "unexpected: {err}");
    assert!(err.contains("56"), "refusal names mainnet chain: {err}");
}

#[test]
fn c32_bsc_testnet_token_pin_mismatch_refused() {
    use sweeproute_core::constants::BSC_TESTNET_USDT;
    let ok = from_toml(&format!("bsc_testnet_usdt = \"{BSC_TESTNET_USDT}\"")).unwrap();
    assert_eq!(ok.bsc_testnet_token(), BSC_TESTNET_USDT);
    // Unset field falls back to the same core pin, never to none.
    let unset = from_toml("").unwrap();
    assert_eq!(unset.bsc_testnet_token(), BSC_TESTNET_USDT);
    let err =
        from_toml("bsc_testnet_usdt = \"0x1000000000000000000000000000000000000001\"").unwrap_err();
    assert!(err.contains("BSC_TESTNET_USDT"), "unexpected: {err}");
    let err = from_toml("bsc_testnet_usdt = \"not-an-address\"").unwrap_err();
    assert!(err.contains("BSC_TESTNET_USDT"), "unexpected: {err}");
}

#[test]
fn c32_bsc_testnet_collector_shape_and_plan() {
    let err = from_toml("platform_collector_97 = \"0x123\"").unwrap_err();
    assert!(err.contains("PLATFORM_COLLECTOR_97"), "unexpected: {err}");
    // The full chain-97 shape renders enabled in the plan with the
    // core token pin, 18 decimals and the default confirmations.
    let cfg = from_toml(
        "bsc_testnet_factory = \"0x2000000000000000000000000000000000000002\"\n\
         platform_collector_97 = \"0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199\"",
    )
    .unwrap();
    let endpoints = std::collections::HashMap::from([(
        97u64,
        vec!["https://data-seed-prebsc-1-s1.binance.org:8545".to_string()],
    )]);
    let plan = cfg.effective_plan(&endpoints);
    assert_eq!(plan["chain_97.state"], "enabled");
    assert_eq!(
        plan["chain_97.token"],
        sweeproute_core::constants::BSC_TESTNET_USDT
    );
    assert_eq!(plan["chain_97.token_decimals"], "18");
    assert_eq!(plan["chain_97.confirmations"], "3");
    assert_eq!(plan["chain_97.rpc_var"], "BSC_TESTNET_RPC_URL");
    assert_eq!(
        plan["chain_97.collector"],
        "0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199"
    );
}

#[test]
fn c32_bsc_testnet_runbook_covers_parked_leg() {
    let runbook = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/BSC-TESTNET-RUNBOOK.md"),
    )
    .unwrap();
    for marker in [
        "NOT EXECUTED",
        "BSC_TESTNET_FACTORY",
        "BSC_TESTNET_USDT",
        "PLATFORM_COLLECTOR_97",
        "BSC_TESTNET_RPC_URL_REF",
        "BSC_TESTNET_DEPLOY_CONFIRM",
        "DEPLOY TO BSC TESTNET",
        "0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199",
        "live BSC testnet factory deployment awaits tBNB faucet funding of the deployer by Sohail, then the guarded deploy script run",
    ] {
        assert!(
            runbook.contains(marker),
            "BSC-TESTNET-RUNBOOK.md is missing the required marker: {marker}"
        );
    }
}

#[test]
fn fiat_region_local_exact_true_false_only() {
    use sweeproute_core::signedconfig::RailRegion;
    // Absent everywhere: every region is undecided.
    let cfg = from_toml("").unwrap();
    for region in RailRegion::ALL {
        assert_eq!(cfg.fiat_region_local(region), None, "{}", region.wire());
    }
    // Exact "true" is on and exact "false" is off, per region;
    // the keys are independent.
    let cfg = from_toml("fiat_region_upi = \"false\"\nfiat_region_gulf = \"true\"\n").unwrap();
    assert_eq!(cfg.fiat_region_local(RailRegion::Upi), Some(false));
    assert_eq!(cfg.fiat_region_local(RailRegion::Gulf), Some(true));
    assert_eq!(cfg.fiat_region_local(RailRegion::Spei), None);
    // Anything else is undecided, never a guess: capitalised,
    // padded and numeric forms all stay undecided (untrimmed
    // raw semantics, like the other exact opt-ins).
    for raw in ["True", "FALSE", " true", "false ", "1", "0", "yes"] {
        let cfg = from_toml(&format!("fiat_region_upi = \"{raw}\"")).unwrap();
        assert_eq!(cfg.fiat_region_local(RailRegion::Upi), None, "{raw:?}");
    }
}

/// C43: the creation-wait bounds come from central config only —
/// the raw fields flow through the typed accessors with their
/// defaults and clamps, so a deployment changes the queue's bounds
/// with no code change.
#[test]
fn creation_wait_accessors_read_central_config_with_clamps() {
    let mut cfg = Config {
        creation_wait_max_secs: Some("9".to_string()),
        creation_wait_per_key_cap: Some("7".to_string()),
        creation_wait_global_cap: Some("42".to_string()),
        ..Config::default()
    };
    assert_eq!(cfg.creation_wait_max_secs(), 9);
    assert_eq!(cfg.creation_wait_per_key_cap(), 7);
    assert_eq!(cfg.creation_wait_global_cap(), 42);
    // Clamps: the wait never exceeds a minute, the caps never
    // reach zero (a zero cap would refuse every waited creation).
    cfg.creation_wait_max_secs = Some("3600".to_string());
    cfg.creation_wait_per_key_cap = Some("0".to_string());
    cfg.creation_wait_global_cap = Some("0".to_string());
    assert_eq!(cfg.creation_wait_max_secs(), 60);
    assert_eq!(cfg.creation_wait_per_key_cap(), 1);
    assert_eq!(cfg.creation_wait_global_cap(), 1);
    // Zero is a valid wait: it disables waiting by the operator's
    // own choice.
    cfg.creation_wait_max_secs = Some("0".to_string());
    assert_eq!(cfg.creation_wait_max_secs(), 0);
    // An unparsable value falls back to the default.
    cfg.creation_wait_max_secs = Some("soon".to_string());
    assert_eq!(cfg.creation_wait_max_secs(), 20);
}

/// C46: the fee auto-sweep switch and interval come from
/// central config only. The switch is an exact-`true` opt-in
/// that defaults OFF (the tick moves real funds); the interval
/// defaults to the design's one minute and clamps like the
/// sweeper interval.
#[test]
fn fee_sweep_accessors_read_central_config_with_clamps() {
    let mut cfg = Config::default();
    assert!(!cfg.fee_sweep_enabled());
    assert_eq!(cfg.fee_sweep_interval_secs(), 60);
    cfg.fee_sweep_enabled = Some("true".to_string());
    assert!(cfg.fee_sweep_enabled());
    // Anything but the exact string leaves the tick off.
    cfg.fee_sweep_enabled = Some("1".to_string());
    assert!(!cfg.fee_sweep_enabled());
    cfg.fee_sweep_interval_secs = Some("120".to_string());
    assert_eq!(cfg.fee_sweep_interval_secs(), 120);
    cfg.fee_sweep_interval_secs = Some("1".to_string());
    assert_eq!(cfg.fee_sweep_interval_secs(), 10);
    cfg.fee_sweep_interval_secs = Some("99999".to_string());
    assert_eq!(cfg.fee_sweep_interval_secs(), 3600);
    cfg.fee_sweep_interval_secs = Some("soon".to_string());
    assert_eq!(cfg.fee_sweep_interval_secs(), 60);
}

#[test]
fn secret_provider_and_env_ref_accessors_preserve_legacy_semantics() {
    figment::Jail::expect_with(|jail| {
        jail.set_env("SECRET_PROVIDER", "  encrypted-file  ");
        let cfg = Config::load().expect("load with SECRET_PROVIDER");
        assert_eq!(cfg.secret_provider(), Some("  encrypted-file  "));

        jail.set_env("PIN_CFG_VAR_REF", "secret://file/item");
        jail.set_env("PIN_CFG_VAR", "plain-val");
        assert_eq!(
            cfg.env_ref_value("PIN_CFG_VAR").as_deref(),
            Some("secret://file/item")
        );
        assert_eq!(cfg.env_value("PIN_CFG_VAR").as_deref(), Some("plain-val"));

        jail.set_env("PIN_CFG_VAR_REF", "   ");
        assert_eq!(cfg.env_ref_value("PIN_CFG_VAR"), None);
        assert_eq!(cfg.env_value("PIN_CFG_UNSET"), None);
        Ok(())
    });
}
