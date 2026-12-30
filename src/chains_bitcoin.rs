//! BDK Bitcoin watch + sweep boundary, feature `chains-bitcoin`, off
//! by default.
//!
//! This module is the only BDK call site in the node. It builds a
//! watch-only wallet from operator-supplied public descriptors
//! (BIP84 `wpkh(...)` over an xpub/tpub), derives deposit addresses,
//! syncs and watches confirmations through a configured Esplora
//! endpoint, and builds sweep transactions as PSBTs.
//!
//! The node never holds a seed and never stores a private key. Sweep
//! signing is delegated to the caller-owned key path: the caller
//! passes a signing descriptor (for example an xprv descriptor held
//! by an external signer) to [`BitcoinWatchWallet::sign_psbt`] for
//! that one call; the key material is turned into a BDK
//! `SignersContainer` in memory, used once, and dropped. This follows
//! the BDK 3.2 direction: wallet-owned signing is deprecated, PSBTs
//! are signed with caller-owned keys via `sign_with_signers`.
//!
//! Testnet and signet only. Mainnet configuration fails closed, in
//! line with the node's testnet-only money rule. Neither the Esplora
//! URL nor any descriptor is ever included in an error message,
//! because a descriptor or URL can carry sensitive material.

use std::fmt;

use bdk_esplora::EsploraAsyncExt;
use bdk_wallet::bitcoin::{Amount, FeeRate, Network, Psbt, Transaction, Txid};
use bdk_wallet::descriptor::IntoWalletDescriptor;
use bdk_wallet::signer::SignersContainer;
use bdk_wallet::{KeychainKind, SignOptions, Wallet};

/// Networks this boundary will operate on. Mainnet is refused.
fn check_network(network: Network) -> Result<(), BitcoinChainError> {
    match network {
        Network::Testnet | Network::Signet => Ok(()),
        Network::Bitcoin | Network::Regtest | _ => Err(BitcoinChainError::MainnetOrLocalRefused),
    }
}

/// Validated configuration for one Bitcoin watch connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitcoinChainConfig {
    network: Network,
    esplora_url: String,
}

impl BitcoinChainConfig {
    /// Build a configuration, failing closed on a mainnet/local
    /// network, an empty or blank Esplora URL, a URL that does not
    /// parse, a scheme other than `http` or `https`, or a URL with
    /// no host. The URL itself is never echoed in an error.
    ///
    /// # Errors
    /// Returns the matching [`BitcoinChainError`] variant.
    pub fn new(network: Network, esplora_url: &str) -> Result<Self, BitcoinChainError> {
        check_network(network)?;
        let trimmed = esplora_url.trim();
        if trimmed.is_empty() {
            return Err(BitcoinChainError::EmptyEsploraUrl);
        }
        let parsed: url::Url =
            url::Url::parse(trimmed).map_err(|_| BitcoinChainError::InvalidEsploraUrl)?;
        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err(BitcoinChainError::UnsupportedEsploraUrlScheme);
        }
        if parsed.host_str().is_none() {
            return Err(BitcoinChainError::InvalidEsploraUrl);
        }
        Ok(Self {
            network,
            esplora_url: trimmed.to_string(),
        })
    }

    #[must_use]
    pub fn network(&self) -> Network {
        self.network
    }

    /// The configured Esplora URL. Treat as sensitive and never log.
    #[must_use]
    pub fn esplora_url(&self) -> &str {
        &self.esplora_url
    }
}

/// Failures from the Bitcoin boundary. No variant carries a
/// descriptor, a private key, or the Esplora URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitcoinChainError {
    MainnetOrLocalRefused,
    EmptyEsploraUrl,
    InvalidEsploraUrl,
    UnsupportedEsploraUrlScheme,
    InvalidDescriptor,
    InvalidAddress,
    InvalidTxid,
    InvalidAmount,
    InvalidFeeRate,
    WalletCreateFailed,
    ClientBuildFailed,
    SyncFailed,
    BuildTxFailed,
    SignFailed,
    NotFinalized,
    ExtractTxFailed,
    BroadcastFailed,
    StatusReadFailed,
}

impl fmt::Display for BitcoinChainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::MainnetOrLocalRefused => {
                "bitcoin network refused: testnet and signet only (fail-closed)"
            }
            Self::EmptyEsploraUrl => "esplora URL is empty (fail-closed)",
            Self::InvalidEsploraUrl => "esplora URL is invalid (fail-closed)",
            Self::UnsupportedEsploraUrlScheme => {
                "esplora URL scheme is not http or https (fail-closed)"
            }
            Self::InvalidDescriptor => "wallet descriptor is invalid (fail-closed)",
            Self::InvalidAddress => "bitcoin address is invalid for this network (fail-closed)",
            Self::InvalidTxid => "transaction id is invalid (fail-closed)",
            Self::InvalidAmount => "amount must be greater than zero (fail-closed)",
            Self::InvalidFeeRate => "fee rate must be greater than zero (fail-closed)",
            Self::WalletCreateFailed => "watch wallet creation failed (fail-closed)",
            Self::ClientBuildFailed => "esplora client construction failed (fail-closed)",
            Self::SyncFailed => "esplora sync failed (fail-closed)",
            Self::BuildTxFailed => "sweep PSBT build failed (fail-closed)",
            Self::SignFailed => "caller-owned PSBT signing failed (fail-closed)",
            Self::NotFinalized => "PSBT was not fully signed and finalized (fail-closed)",
            Self::ExtractTxFailed => "signed PSBT transaction extraction failed (fail-closed)",
            Self::BroadcastFailed => "transaction broadcast failed (fail-closed)",
            Self::StatusReadFailed => "transaction status read failed (fail-closed)",
        };
        f.write_str(message)
    }
}

impl std::error::Error for BitcoinChainError {}

/// A watch-only BDK wallet plus its Esplora client. The wallet is
/// in-memory only: no seed, no private key, and no on-disk wallet
/// database is created by this boundary.
pub struct BitcoinWatchWallet {
    config: BitcoinChainConfig,
    wallet: Wallet,
    client: bdk_esplora::esplora_client::AsyncClient,
}

impl std::fmt::Debug for BitcoinWatchWallet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BitcoinWatchWallet")
            .field("network", &self.config.network())
            .finish_non_exhaustive()
    }
}

impl BitcoinWatchWallet {
    /// Create a watch-only wallet from public descriptors, for
    /// example `wpkh(tpub.../0/*)` (external) and `wpkh(tpub.../1/*)`
    /// (internal/change). Descriptors carrying private key material
    /// are refused: this wallet must be watch-only. Construction is
    /// local and performs no network call.
    ///
    /// # Errors
    /// Returns [`BitcoinChainError::InvalidDescriptor`] for a
    /// malformed descriptor or one containing private key material,
    /// and [`BitcoinChainError::WalletCreateFailed`] if BDK rejects
    /// the descriptor pair for the configured network.
    pub fn new(
        config: BitcoinChainConfig,
        external_descriptor: &str,
        internal_descriptor: &str,
    ) -> Result<Self, BitcoinChainError> {
        if external_descriptor.contains("prv") || internal_descriptor.contains("prv") {
            return Err(BitcoinChainError::InvalidDescriptor);
        }
        let wallet = Wallet::create(
            external_descriptor.to_string(),
            internal_descriptor.to_string(),
        )
        .network(config.network())
        .create_wallet_no_persist()
        .map_err(|_| BitcoinChainError::WalletCreateFailed)?;
        let client = bdk_esplora::esplora_client::Builder::new(config.esplora_url())
            .build_async()
            .map_err(|_| BitcoinChainError::ClientBuildFailed)?;
        Ok(Self {
            config,
            wallet,
            client,
        })
    }

    #[must_use]
    pub fn network(&self) -> Network {
        self.config.network()
    }

    /// Reveal the next unused external (deposit) address and its
    /// BIP84 derivation index.
    pub fn reveal_next_address(&mut self) -> (String, u32) {
        let info = self.wallet.reveal_next_address(KeychainKind::External);
        (info.address.to_string(), info.index)
    }

    /// Peek at the external address at `index` without revealing it.
    #[must_use]
    pub fn peek_address(&self, index: u32) -> String {
        self.wallet
            .peek_address(KeychainKind::External, index)
            .address
            .to_string()
    }

    /// Full Esplora scan of both keychains (gap limit 20), applying
    /// the result to the wallet. This is the confirmation-watching
    /// entry point: after a sync, [`Self::balance_sat`] and the
    /// wallet's transaction set reflect what Esplora reports.
    ///
    /// # Errors
    /// Returns [`BitcoinChainError::SyncFailed`] on any Esplora or
    /// wallet-apply failure.
    pub async fn sync_full_scan(&mut self) -> Result<(), BitcoinChainError> {
        let request = self.wallet.start_full_scan().build();
        let update = self
            .client
            .full_scan(request, 20, 1)
            .await
            .map_err(|_| BitcoinChainError::SyncFailed)?;
        self.wallet
            .apply_update(update)
            .map_err(|_| BitcoinChainError::SyncFailed)?;
        Ok(())
    }

    /// Incremental Esplora sync of already revealed scripts.
    ///
    /// # Errors
    /// Returns [`BitcoinChainError::SyncFailed`] on failure.
    pub async fn sync_revealed(&mut self) -> Result<(), BitcoinChainError> {
        let request = self.wallet.start_sync_with_revealed_spks().build();
        let update = self
            .client
            .sync(request, 1)
            .await
            .map_err(|_| BitcoinChainError::SyncFailed)?;
        self.wallet
            .apply_update(update)
            .map_err(|_| BitcoinChainError::SyncFailed)?;
        Ok(())
    }

    /// Total balance in satoshis as currently known to the wallet
    /// (zero until a sync finds funds).
    #[must_use]
    pub fn balance_sat(&self) -> u64 {
        self.wallet.balance().total().to_sat()
    }

    /// Confirmation count for a transaction as reported by Esplora:
    /// `Ok(None)` while unconfirmed, `Ok(Some(n))` with `n >= 1`
    /// once mined.
    ///
    /// # Errors
    /// Returns [`BitcoinChainError::InvalidTxid`] for a malformed
    /// id and [`BitcoinChainError::StatusReadFailed`] on an Esplora
    /// failure.
    pub async fn confirmations(&self, txid: &str) -> Result<Option<u64>, BitcoinChainError> {
        let txid: Txid = txid.parse().map_err(|_| BitcoinChainError::InvalidTxid)?;
        let status = self
            .client
            .get_tx_status(&txid)
            .await
            .map_err(|_| BitcoinChainError::StatusReadFailed)?;
        if !status.confirmed {
            return Ok(None);
        }
        let block_height = status
            .block_height
            .ok_or(BitcoinChainError::StatusReadFailed)?;
        let tip = self
            .client
            .get_height()
            .await
            .map_err(|_| BitcoinChainError::StatusReadFailed)?;
        if tip < block_height {
            return Err(BitcoinChainError::StatusReadFailed);
        }
        Ok(Some(u64::from(tip - block_height) + 1))
    }

    /// Build an unsigned sweep PSBT paying `amount_sat` to
    /// `recipient` at `fee_rate_sat_per_vb`. The PSBT is returned in
    /// base64 form for handoff to the caller-owned signer.
    ///
    /// # Errors
    /// Fails closed on a zero amount or fee rate, an address that is
    /// not valid for this network, or a BDK build failure such as
    /// insufficient confirmed funds.
    pub fn build_sweep_psbt(
        &mut self,
        recipient: &str,
        amount_sat: u64,
        fee_rate_sat_per_vb: u64,
    ) -> Result<String, BitcoinChainError> {
        if amount_sat == 0 {
            return Err(BitcoinChainError::InvalidAmount);
        }
        if fee_rate_sat_per_vb == 0 {
            return Err(BitcoinChainError::InvalidFeeRate);
        }
        let fee_rate = FeeRate::from_sat_per_vb(fee_rate_sat_per_vb)
            .ok_or(BitcoinChainError::InvalidFeeRate)?;
        let address: bdk_wallet::bitcoin::Address<bdk_wallet::bitcoin::address::NetworkUnchecked> =
            recipient
                .parse()
                .map_err(|_| BitcoinChainError::InvalidAddress)?;
        let address = address
            .require_network(self.config.network())
            .map_err(|_| BitcoinChainError::InvalidAddress)?;
        let mut builder = self.wallet.build_tx();
        builder
            .add_recipient(address.script_pubkey(), Amount::from_sat(amount_sat))
            .fee_rate(fee_rate);
        let psbt = builder
            .finish()
            .map_err(|_| BitcoinChainError::BuildTxFailed)?;
        Ok(psbt.to_string())
    }

    /// Sign a PSBT through the caller-owned key path. The caller
    /// passes its signing descriptor (for example
    /// `wpkh(tprv.../0/*)`) for this call only; the key map is built
    /// in memory, used via BDK's `sign_with_signers`, and dropped
    /// with the container when this function returns. Nothing is
    /// stored on the wallet or on disk.
    ///
    /// Returns the signed PSBT in base64 form once BDK reports it
    /// finalized.
    ///
    /// # Errors
    /// Fails closed on an unparseable PSBT or signing descriptor, a
    /// signing failure, or a PSBT that did not finalize (for example
    /// because the caller's keys do not cover every input).
    pub fn sign_psbt(
        &self,
        psbt_base64: &str,
        caller_signing_descriptor: &str,
    ) -> Result<String, BitcoinChainError> {
        let mut psbt: Psbt = psbt_base64
            .parse()
            .map_err(|_| BitcoinChainError::SignFailed)?;
        let network_kind = bdk_wallet::bitcoin::NetworkKind::from(self.config.network());
        let (_, keymap) = caller_signing_descriptor
            .into_wallet_descriptor(self.wallet.secp_ctx(), network_kind)
            .map_err(|_| BitcoinChainError::SignFailed)?;
        let container = SignersContainer::build(
            keymap,
            self.wallet.public_descriptor(KeychainKind::External),
            self.wallet.secp_ctx(),
        );
        let finalized = self
            .wallet
            .sign_with_signers(&mut psbt, &[&container], SignOptions::default())
            .map_err(|_| BitcoinChainError::SignFailed)?;
        if !finalized {
            return Err(BitcoinChainError::NotFinalized);
        }
        Ok(psbt.to_string())
    }

    /// Extract the final transaction from a finalized PSBT.
    ///
    /// # Errors
    /// Returns [`BitcoinChainError::ExtractTxFailed`] if the PSBT
    /// is not finalized or cannot be extracted.
    pub fn extract_transaction(psbt_base64: &str) -> Result<Transaction, BitcoinChainError> {
        let psbt: Psbt = psbt_base64
            .parse()
            .map_err(|_| BitcoinChainError::ExtractTxFailed)?;
        psbt.extract_tx()
            .map_err(|_| BitcoinChainError::ExtractTxFailed)
    }

    /// Broadcast a fully signed transaction through Esplora and
    /// return its txid.
    ///
    /// # Errors
    /// Returns [`BitcoinChainError::BroadcastFailed`] on failure.
    pub async fn broadcast(&self, tx: &Transaction) -> Result<String, BitcoinChainError> {
        self.client
            .broadcast(tx)
            .await
            .map_err(|_| BitcoinChainError::BroadcastFailed)?;
        Ok(tx.compute_txid().to_string())
    }

    /// Test-only helper: credit the wallet with a confirmed UTXO
    /// by applying a local chain update carrying one anchored
    /// funding transaction, mirroring `bdk_wallet::test_utils`.
    /// No Esplora call and no real funds are involved.
    #[cfg(test)]
    fn credit_confirmed_utxo(&mut self, amount_sat: u64) {
        use std::sync::Arc;

        use bdk_chain::{BlockId, CheckPoint, ConfirmationBlockTime, TxUpdate};
        use bdk_wallet::bitcoin::hashes::Hash as _;
        use bdk_wallet::bitcoin::{
            absolute, transaction, BlockHash, OutPoint, Transaction, TxIn, TxOut,
        };
        use bdk_wallet::Update;

        let script = self
            .wallet
            .peek_address(KeychainKind::External, 0)
            .address
            .script_pubkey();
        let funding_tx = Transaction {
            version: transaction::Version::TWO,
            lock_time: absolute::LockTime::ZERO,
            input: vec![TxIn {
                previous_output: OutPoint {
                    txid: Txid::all_zeros(),
                    vout: 0,
                },
                ..Default::default()
            }],
            output: vec![TxOut {
                value: Amount::from_sat(amount_sat),
                script_pubkey: script,
            }],
        };
        let genesis = BlockId {
            height: 0,
            hash: BlockHash::from_slice(self.wallet.network().chain_hash().as_bytes()).unwrap(),
        };
        let block = BlockId {
            height: 42,
            hash: BlockHash::all_zeros(),
        };
        let mut update = Update {
            chain: CheckPoint::from_block_ids([genesis, block]).ok(),
            ..Default::default()
        };
        let funding_txid = funding_tx.compute_txid();
        let mut tx_update = TxUpdate::default();
        tx_update.txs = [Arc::new(funding_tx)].into();
        tx_update.anchors = [(
            ConfirmationBlockTime {
                block_id: block,
                confirmation_time: 42,
            },
            funding_txid,
        )]
        .into();
        update.tx_update = tx_update;
        update.last_active_indices.insert(KeychainKind::External, 0);
        self.wallet.apply_update(update).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bdk_wallet::bitcoin::bip32::{DerivationPath, Xpriv, Xpub};
    use bdk_wallet::bitcoin::NetworkKind;
    use std::str::FromStr;

    // The tpub string carried in the MVP2 library proof
    // (tpubD6NzVbkrYhZ4...cbHcq) has an invalid base58 checksum and
    // BDK rejects it with "Error while parsing xkey" — verified
    // 2026-12-29 against the proof crate itself. Test wallets are
    // therefore generated in-test from a fixed seed instead of
    // trusting a copied vector.
    const BAD_CHECKSUM_TPUB: &str = "wpkh(tpubD6NzVbkrYhZ4XgiXtGrdWubjCosvYP77GfXjzQHjZv7FeeWQ2cFcM85GPfdpih5GfPcsDkDmjyUWYfcYYmaAXqXWw4pKaw5cHSFJLJcbHcq/0/*)";

    fn testnet_config() -> BitcoinChainConfig {
        BitcoinChainConfig::new(Network::Testnet, "https://blockstream.info/testnet/api").unwrap()
    }

    /// Deterministic throwaway testnet account (seed [7u8; 32],
    /// BIP84 path m/84h/1h/0h) generated in-test. It exists only
    /// inside the test process and controls no real funds.
    fn test_account() -> (String, String, String) {
        let seed = [7u8; 32];
        let master = Xpriv::new_master(Network::Testnet, &seed).unwrap();
        // Borrow a secp context from a throwaway BDK wallet built
        // from the master key itself; the context type is not
        // nameable outside bdk_wallet, and this module never names
        // the signing-key stack (static gate C1.R1).
        let throwaway =
            Wallet::create(format!("wpkh({master}/0/*)"), format!("wpkh({master}/1/*)"))
                .network(Network::Testnet)
                .create_wallet_no_persist()
                .unwrap();
        let secp = throwaway.secp_ctx();
        let path = DerivationPath::from_str("m/84h/1h/0h").unwrap();
        let account = master.derive_priv(secp, &path).unwrap();
        let xpub = Xpub::from_priv(secp, &account);
        (
            format!("wpkh({xpub}/0/*)"),
            format!("wpkh({xpub}/1/*)"),
            format!("wpkh({account}/0/*)"),
        )
    }

    fn watch_wallet() -> BitcoinWatchWallet {
        let (external, internal, _signer) = test_account();
        BitcoinWatchWallet::new(testnet_config(), &external, &internal).unwrap()
    }

    #[test]
    fn mainnet_and_regtest_are_refused() {
        assert_eq!(
            BitcoinChainConfig::new(Network::Bitcoin, "https://example.invalid/api"),
            Err(BitcoinChainError::MainnetOrLocalRefused)
        );
        assert_eq!(
            BitcoinChainConfig::new(Network::Regtest, "https://example.invalid/api"),
            Err(BitcoinChainError::MainnetOrLocalRefused)
        );
    }

    #[test]
    fn bad_esplora_urls_fail_closed_without_echo() {
        for bad in ["", "   ", "not-a-url", "ftp://example.invalid/api"] {
            let error = BitcoinChainConfig::new(Network::Testnet, bad).unwrap_err();
            assert!(!error.to_string().contains("example.invalid"), "{bad}");
        }
        assert_eq!(
            BitcoinChainConfig::new(Network::Testnet, ""),
            Err(BitcoinChainError::EmptyEsploraUrl)
        );
        assert_eq!(
            BitcoinChainConfig::new(Network::Testnet, "ftp://example.invalid/api"),
            Err(BitcoinChainError::UnsupportedEsploraUrlScheme)
        );
    }

    #[test]
    fn watch_wallet_derives_bip84_testnet_addresses() {
        let mut wallet = watch_wallet();
        let (address, index) = wallet.reveal_next_address();
        assert_eq!(index, 0);
        assert!(
            address.starts_with("tb1q"),
            "testnet BIP84 address: {address}"
        );
        assert_eq!(wallet.peek_address(0), address);
        let (second, second_index) = wallet.reveal_next_address();
        assert_eq!(second_index, 1);
        assert_ne!(second, address);
        assert_eq!(wallet.balance_sat(), 0);
    }

    #[test]
    fn private_descriptors_are_refused_for_the_watch_wallet() {
        let (_external, internal, signer) = test_account();
        let error = BitcoinWatchWallet::new(testnet_config(), &signer, &internal).unwrap_err();
        assert_eq!(error, BitcoinChainError::InvalidDescriptor);
    }

    #[test]
    fn bad_checksum_descriptor_is_rejected() {
        let (_external, internal, _signer) = test_account();
        let error =
            BitcoinWatchWallet::new(testnet_config(), BAD_CHECKSUM_TPUB, &internal).unwrap_err();
        assert_eq!(error, BitcoinChainError::WalletCreateFailed);
    }

    #[test]
    fn sweep_build_fails_closed_without_funds_and_on_bad_inputs() {
        let mut wallet = watch_wallet();
        let (address, _) = wallet.reveal_next_address();
        assert_eq!(
            wallet.build_sweep_psbt(&address, 0, 2),
            Err(BitcoinChainError::InvalidAmount)
        );
        assert_eq!(
            wallet.build_sweep_psbt(&address, 1_000, 0),
            Err(BitcoinChainError::InvalidFeeRate)
        );
        assert_eq!(
            wallet.build_sweep_psbt("not-an-address", 1_000, 2),
            Err(BitcoinChainError::InvalidAddress)
        );
        // No funds have been synced, so a well-formed request must
        // fail as a build error, never invent a PSBT.
        assert_eq!(
            wallet.build_sweep_psbt(&address, 1_000, 2),
            Err(BitcoinChainError::BuildTxFailed)
        );
    }

    #[test]
    fn sweep_psbt_signs_through_caller_owned_key_path() {
        let (external_pub, internal_pub, caller_signer) = test_account();
        let mut wallet =
            BitcoinWatchWallet::new(testnet_config(), &external_pub, &internal_pub).unwrap();

        let (deposit, _) = wallet.reveal_next_address();
        wallet.credit_confirmed_utxo(100_000);
        assert_eq!(wallet.balance_sat(), 100_000);

        let psbt = wallet.build_sweep_psbt(&deposit, 50_000, 2).unwrap();
        // The watch wallet alone cannot sign: a public descriptor as
        // the "signer" must fail closed.
        assert!(wallet.sign_psbt(&psbt, &external_pub).is_err());
        // The caller-owned private descriptor signs and finalizes.
        let signed = wallet.sign_psbt(&psbt, &caller_signer).unwrap();
        let tx = BitcoinWatchWallet::extract_transaction(&signed).unwrap();
        assert_eq!(tx.input.len(), 1);
        assert!(!tx.output.is_empty());
    }

    #[tokio::test]
    async fn confirmations_rejects_a_malformed_txid() {
        let wallet = watch_wallet();
        assert_eq!(
            wallet.confirmations("not-a-txid").await,
            Err(BitcoinChainError::InvalidTxid)
        );
    }

    /// Live public-testnet proof (not run in CI): a full Esplora
    /// scan of a fresh generated watch wallet against the public
    /// Blockstream testnet endpoint must succeed and report zero
    /// balance. Funding this wallet would need a human faucet
    /// session, so the funded leg stops here by design.
    #[tokio::test]
    #[ignore = "live public testnet call; run manually with --ignored"]
    async fn live_testnet_esplora_sync_reports_zero_for_a_fresh_wallet() {
        let mut wallet = watch_wallet();
        let (address, _) = wallet.reveal_next_address();
        assert!(address.starts_with("tb1q"));
        wallet.sync_full_scan().await.unwrap();
        assert_eq!(wallet.balance_sat(), 0);
        wallet.sync_revealed().await.unwrap();
    }

    /// Read one required shell environment variable for a live
    /// driver. The value is never committed and never printed;
    /// only the variable name appears in the failure text.
    fn live_env(name: &str) -> String {
        std::env::var(name).unwrap_or_else(|_| panic!("{name} must be set in the shell"))
    }

    fn live_env_u64(name: &str) -> Option<u64> {
        std::env::var(name).ok().map(|text| {
            text.trim()
                .parse()
                .expect("live amount must be a whole number")
        })
    }

    /// Live funded sweep proof (not run in CI): the funded leg
    /// the zero-balance live test above stops short of. Inputs
    /// arrive only through shell environment variables at run
    /// time — the two public descriptors, the caller-owned
    /// signing descriptor and the sweep destination — so nothing
    /// secret or proof-specific is committed. The flow is the
    /// module's own sweep path end to end against the public
    /// Blockstream testnet endpoint: sync, build, sign through
    /// the caller-owned key path, extract, broadcast, then poll
    /// until the sweep transaction has a confirmation.
    ///
    /// Amount rule: an explicit amount variable wins; otherwise
    /// the proof sweeps 50,000 sat when the confirmed balance is
    /// at least 60,000 sat, and half the confirmed balance below
    /// that, mirroring the funded-proof preparation report.
    #[tokio::test]
    #[ignore = "live funded testnet sweep; run manually with --ignored"]
    async fn live_funded_sweep_proof() {
        let external = live_env("SWEEPROUTE_BTC_EXTERNAL_DESCRIPTOR");
        let internal = live_env("SWEEPROUTE_BTC_INTERNAL_DESCRIPTOR");
        let signer = live_env("SWEEPROUTE_BTC_SIGNING_DESCRIPTOR");
        let destination = live_env("SWEEPROUTE_BTC_SWEEP_DESTINATION");
        let esplora_url = std::env::var("SWEEPROUTE_BTC_ESPLORA_URL")
            .unwrap_or_else(|_| "https://blockstream.info/testnet/api".to_string());
        let fee_rate = live_env_u64("SWEEPROUTE_BTC_FEE_RATE_SAT_VB").unwrap_or(2);

        let config = BitcoinChainConfig::new(Network::Testnet, &esplora_url).unwrap();
        let mut wallet = BitcoinWatchWallet::new(config, &external, &internal).unwrap();

        let (deposit, index) = wallet.reveal_next_address();
        assert_eq!(index, 0);
        if let Ok(expected) = std::env::var("SWEEPROUTE_BTC_EXPECTED_DEPOSIT") {
            assert_eq!(deposit, expected, "funded deposit address mismatch");
        }
        println!("deposit address: {deposit}");

        wallet.sync_full_scan().await.unwrap();
        let balance = wallet.balance_sat();
        println!("confirmed balance: {balance} sat");
        let amount = match live_env_u64("SWEEPROUTE_BTC_SWEEP_SAT") {
            Some(amount) => amount,
            None if balance >= 60_000 => 50_000,
            None => balance / 2,
        };
        assert!(amount > 0, "nothing sweepable: balance {balance} sat");

        let psbt = wallet
            .build_sweep_psbt(&destination, amount, fee_rate)
            .unwrap();
        let signed = wallet.sign_psbt(&psbt, &signer).unwrap();
        let tx = BitcoinWatchWallet::extract_transaction(&signed).unwrap();
        let txid = wallet.broadcast(&tx).await.unwrap();
        println!("sweep txid: {txid}");

        // Testnet blocks arrive roughly every ten minutes; poll
        // for up to about thirty minutes before giving up.
        let mut confirmed = None;
        for _ in 0..60 {
            if let Ok(Some(count)) = wallet.confirmations(&txid).await {
                confirmed = Some(count);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
        let count = confirmed.expect("sweep must confirm on testnet");
        println!("sweep confirmed with {count} confirmation(s)");
    }

    #[test]
    fn network_kind_is_test_for_testnet() {
        // Guards the signer-descriptor parsing path used above.
        assert_eq!(NetworkKind::from(Network::Testnet), NetworkKind::Test);
    }
}
