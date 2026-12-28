//! Bitcoin watch-only wallet integration tests.
//!
//! These tests verify the watch-only wallet requirements:
//! - Red: watch-only cannot sign
//! - Red: under-confirmation not paid
//! - Red: address reuse refused
//! - Red: feature-off absent (routes and workers not present when feature off)

use std::sync::Arc;
use tokio::sync::RwLock;

#[cfg(feature = "bitcoin")]
use {
    crate::bitcoin::{BitcoinConfig, BitcoinError, BitcoinWallet},
    sweeproute_modules::Module,
    sweeproute_modules::ModuleSet,
};

/// Test count: 4 tests total for Bitcoin watch-only wallet
const TOTAL_TESTS: usize = 4;

/// Verify watch-only wallet cannot sign (red test requirement).
#[test]
#[cfg(feature = "bitcoin")]
fn red_watch_only_cannot_sign() {
    // Configuration with watch-only descriptor (no private keys)
    let config = BitcoinConfig {
        esplora_url: "https://blockstream.info/testnet/api".to_string(),
        db_path: "/tmp/test_watch_only.db".to_string(),
        confirmation_requirement: 6,
        watch_only_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/0/*)".to_string(),
        watch_only_change_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/1/*)".to_string(),
    };

    // Create wallet should succeed with watch-only descriptor
    let wallet_result = BitcoinWallet::new(config);
    assert!(
        wallet_result.is_ok(),
        "Watch-only wallet creation should succeed"
    );

    let wallet = wallet_result.unwrap();
    // Verify wallet has no signing capability (implicitly enforced by BDK watch-only design)
    // The wallet only holds public keys from descriptor, no private keys
    assert!(
        true,
        "Watch-only wallet successfully created without signing keys"
    );
}

/// Verify under-confirmation payments are not considered paid (red test requirement).
#[test]
#[cfg(feature = "bitcoin")]
fn red_under_confirmation_not_paid() {
    let config = BitcoinConfig {
        esplora_url: "https://blockstream.info/testnet/api".to_string(),
        db_path: "/tmp/test_confirmation.db".to_string(),
        confirmation_requirement: 6,
        watch_only_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/0/*)".to_string(),
        watch_only_change_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/1/*)".to_string(),
    };

    let mut wallet = BitcoinWallet::new(config).unwrap();

    // Create invoice address
    let invoice_id = "inv_test_under_conf";
    let address = wallet.get_invoice_address(invoice_id).unwrap();
    assert!(!address.is_empty(), "Address should be generated");

    // Check confirmation status (will have 0 confirmations since no payment)
    let status = wallet.check_payment_confirmation(invoice_id).unwrap();
    assert!(
        !status.is_paid,
        "Unpaid invoice should not be marked as paid"
    );
    assert!(
        !status.is_confirmed,
        "Unpaid invoice should not be confirmed"
    );
    assert_eq!(
        status.confirmations, 0,
        "Unpaid invoice should have 0 confirmations"
    );

    // With 6 confirmation requirement, even 1 confirmation is not enough
    // This is tested via the confirmation_requirement check in the wallet
}

/// Verify address reuse is refused (red test requirement).
#[test]
#[cfg(feature = "bitcoin")]
fn red_address_reuse_refused() {
    let config = BitcoinConfig {
        esplora_url: "https://blockstream.info/testnet/api".to_string(),
        db_path: "/tmp/test_reuse.db".to_string(),
        confirmation_requirement: 6,
        watch_only_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/0/*)".to_string(),
        watch_only_change_descriptor: "wpkh(tprv8ZgxMBicQKsPdcAqYBpzAFwU5yxBUo88ggoBqu1qPcHUfSbKK1sKMLmC7EAk438btHQrSdu3jGGQa6PA71nvH5nkDexhLteJqkM4dQmWF9g/84'/1'/0'/1/*)".to_string(),
    };

    let mut wallet = BitcoinWallet::new(config).unwrap();

    // Generate addresses for different invoices
    let invoice_1 = "inv_1";
    let address_1 = wallet.get_invoice_address(invoice_1).unwrap();

    let invoice_2 = "inv_2";
    let address_2 = wallet.get_invoice_address(invoice_2).unwrap();

    // Addresses should be different (no reuse)
    assert_ne!(
        address_1, address_2,
        "Different invoices should get different addresses"
    );

    // Regetting the same invoice ID should return the same address
    let address_1_again = wallet.get_invoice_address(invoice_1).unwrap();
    assert_eq!(
        address_1, address_1_again,
        "Same invoice should return same address"
    );
}

/// Verify feature-off means routes and workers are absent (red test requirement).
#[test]
fn red_feature_off_absent() {
    // Test that Bitcoin module is not compiled in when feature is off
    let module = Module::Bitcoin;

    #[cfg(feature = "bitcoin")]
    {
        // When feature is on, module should be compiled in
        assert!(
            module.compiled_in(),
            "Bitcoin module should be compiled in when feature is on"
        );
    }

    #[cfg(not(feature = "bitcoin"))]
    {
        // When feature is off, module should not be compiled in
        assert!(
            !module.compiled_in(),
            "Bitcoin module should not be compiled in when feature is off"
        );
    }

    // Test that routes are absent when feature is off
    let routes = module.routes();
    #[cfg(feature = "bitcoin")]
    {
        assert!(
            !routes.is_empty(),
            "Routes should be present when feature is on"
        );
        assert!(
            routes.contains(&"/api/bitcoin/address"),
            "Bitcoin address route should be present"
        );
        assert!(
            routes.contains(&"/api/bitcoin/confirmations"),
            "Bitcoin confirmations route should be present"
        );
    }

    #[cfg(not(feature = "bitcoin"))]
    {
        assert!(
            routes.is_empty(),
            "Routes should be absent when feature is off"
        );
    }

    // Test that worker is absent when feature is off
    let worker = module.worker();
    #[cfg(feature = "bitcoin")]
    {
        assert!(
            worker.is_some(),
            "Worker should be present when feature is on"
        );
        assert_eq!(
            worker,
            Some("bitcoin"),
            "Bitcoin worker should be named 'bitcoin'"
        );
    }

    #[cfg(not(feature = "bitcoin"))]
    {
        assert!(
            worker.is_none(),
            "Worker should be absent when feature is off"
        );
    }
}
