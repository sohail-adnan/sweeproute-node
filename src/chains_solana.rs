//! Solana LIGHT provider boundary, feature `chains-solana`, off by
//! default.
//!
//! This module is the only Solana call site in the node. It uses the
//! LIGHT set from the MVP2 library report: `solana-rpc-client` 4.5.2
//! with default features off (no pubsub, QUIC or TPU client), plus
//! the pinned component crates for keys, instructions, messages and
//! transactions. `solana-signature` is named directly only because
//! `get_signature_statuses` takes `Signature` values; it is already
//! a pinned transitive dependency of the rpc client at the same
//! version.
//!
//! Watch reads: SOL balance, SPL token account balance, and
//! signature statuses. Sweep: a transaction is built locally
//! (hand-encoded SPL token transfer / associated-token-account
//! instructions and a hand-encoded system transfer, because the
//! LIGHT set carries no SPL helper crates), signed by caller-owned
//! signers passed in for that one call, and sent with
//! `send_and_confirm_transaction`. The node stores no keypair: the
//! only keys here are the caller's `Signer` trait objects, used in
//! memory for the duration of one send.
//!
//! Devnet only. A cluster URL naming mainnet is refused at
//! configuration time, and no code path in this module can be
//! pointed at mainnet without failing that check. The cluster URL
//! may embed a credential, so it is never included in an error.

use std::fmt;
use std::str::FromStr;

use solana_commitment_config::CommitmentConfig;
use solana_hash::Hash;
use solana_instruction::{AccountMeta, Instruction};
use solana_message::Message;
use solana_pubkey::Pubkey;
use solana_rpc_client::rpc_client::RpcClient;
use solana_signature::Signature;
use solana_signer::Signer;
use solana_transaction::Transaction;

/// SPL Token program id (Tokenkeg).
const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
/// SPL Associated Token Account program id.
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
/// System program id.
const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
/// Rent sysvar id.
const RENT_SYSVAR: &str = "SysvarRent111111111111111111111111111111111";

fn program_id(text: &str) -> Pubkey {
    // The constants above are fixed program ids; a parse failure is
    // impossible for these literals and is treated as a build error
    // surfaced by the module tests, not a runtime path.
    Pubkey::from_str(text).unwrap_or_default()
}

/// Validated configuration for one Solana cluster connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolanaChainConfig {
    rpc_url: String,
}

impl SolanaChainConfig {
    /// Build a configuration, failing closed on an empty or blank
    /// URL, a URL that does not parse, a scheme other than `http` or
    /// `https`, a URL with no host, or any URL naming mainnet
    /// (devnet and local clusters only). The URL is never echoed in
    /// an error.
    ///
    /// # Errors
    /// Returns the matching [`SolanaChainError`] variant.
    pub fn new(rpc_url: &str) -> Result<Self, SolanaChainError> {
        let trimmed = rpc_url.trim();
        if trimmed.is_empty() {
            return Err(SolanaChainError::EmptyRpcUrl);
        }
        if trimmed.to_ascii_lowercase().contains("mainnet") {
            return Err(SolanaChainError::MainnetRefused);
        }
        let parsed: url::Url =
            url::Url::parse(trimmed).map_err(|_| SolanaChainError::InvalidRpcUrl)?;
        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err(SolanaChainError::UnsupportedRpcUrlScheme);
        }
        if parsed.host_str().is_none() {
            return Err(SolanaChainError::InvalidRpcUrl);
        }
        Ok(Self {
            rpc_url: trimmed.to_string(),
        })
    }

    /// The configured cluster URL. Treat as sensitive, never log.
    #[must_use]
    pub fn rpc_url(&self) -> &str {
        &self.rpc_url
    }
}

/// Failures from the Solana boundary. No variant carries the RPC
/// URL or any provider-supplied text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolanaChainError {
    EmptyRpcUrl,
    InvalidRpcUrl,
    UnsupportedRpcUrlScheme,
    MainnetRefused,
    InvalidPubkey,
    InvalidSignature,
    InvalidAmount,
    ProviderCallFailed,
    SendFailed,
}

impl fmt::Display for SolanaChainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::EmptyRpcUrl => "RPC URL is empty (fail-closed)",
            Self::InvalidRpcUrl => "RPC URL is invalid (fail-closed)",
            Self::UnsupportedRpcUrlScheme => "RPC URL scheme is not http or https (fail-closed)",
            Self::MainnetRefused => "mainnet cluster refused: devnet only (fail-closed)",
            Self::InvalidPubkey => "solana public key is invalid (fail-closed)",
            Self::InvalidSignature => "solana signature is invalid (fail-closed)",
            Self::InvalidAmount => "amount must be greater than zero (fail-closed)",
            Self::ProviderCallFailed => "solana provider call failed (fail-closed)",
            Self::SendFailed => "solana transaction send failed (fail-closed)",
        };
        f.write_str(message)
    }
}

impl std::error::Error for SolanaChainError {}

fn parse_pubkey(text: &str) -> Result<Pubkey, SolanaChainError> {
    Pubkey::from_str(text.trim()).map_err(|_| SolanaChainError::InvalidPubkey)
}

/// Hand-encoded SPL Token `Transfer` instruction (discriminator 3,
/// amount as little-endian u64). The LIGHT set has no `spl-token`
/// helper crate; this encoding is the documented SPL wire format
/// and is byte-tested below.
#[must_use]
pub fn spl_token_transfer_instruction(
    source: Pubkey,
    destination: Pubkey,
    owner: Pubkey,
    amount: u64,
) -> Instruction {
    let mut data = Vec::with_capacity(9);
    data.push(3u8);
    data.extend_from_slice(&amount.to_le_bytes());
    Instruction {
        program_id: program_id(TOKEN_PROGRAM),
        accounts: vec![
            AccountMeta::new(source, false),
            AccountMeta::new(destination, false),
            AccountMeta::new_readonly(owner, true),
        ],
        data,
    }
}

/// Derive the associated token account address for `owner` and
/// `mint` (ATA program PDA over wallet, token program, mint).
#[must_use]
pub fn associated_token_address(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    let (address, _bump) = Pubkey::find_program_address(
        &[
            owner.as_ref(),
            program_id(TOKEN_PROGRAM).as_ref(),
            mint.as_ref(),
        ],
        &program_id(ATA_PROGRAM),
    );
    address
}

/// Hand-encoded `CreateAssociatedTokenAccount` instruction (empty
/// data is the ATA program's create instruction). Idempotent
/// variant is not used: a send against an existing account fails
/// honestly at the cluster instead of pretending success.
#[must_use]
pub fn create_associated_token_account_instruction(
    payer: Pubkey,
    owner: Pubkey,
    mint: Pubkey,
) -> Instruction {
    let ata = associated_token_address(&owner, &mint);
    Instruction {
        program_id: program_id(ATA_PROGRAM),
        accounts: vec![
            AccountMeta::new(payer, true),
            AccountMeta::new(ata, false),
            AccountMeta::new_readonly(owner, false),
            AccountMeta::new_readonly(mint, false),
            AccountMeta::new_readonly(program_id(SYSTEM_PROGRAM), false),
            AccountMeta::new_readonly(program_id(TOKEN_PROGRAM), false),
            AccountMeta::new_readonly(program_id(RENT_SYSVAR), false),
        ],
        data: Vec::new(),
    }
}

/// Hand-encoded System `Transfer` instruction (discriminator 2 as
/// little-endian u32, then lamports as little-endian u64).
#[must_use]
pub fn system_transfer_instruction(from: Pubkey, to: Pubkey, lamports: u64) -> Instruction {
    let mut data = Vec::with_capacity(12);
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&lamports.to_le_bytes());
    Instruction {
        program_id: program_id(SYSTEM_PROGRAM),
        accounts: vec![AccountMeta::new(from, true), AccountMeta::new(to, false)],
        data,
    }
}

/// Build and sign a transaction locally. Signing keys belong to the
/// caller: they are passed as `Signer` trait objects for this call
/// only and are never stored by this module.
pub fn build_signed_transaction(
    payer: &Pubkey,
    instructions: &[Instruction],
    signers: &[&dyn Signer],
    recent_blockhash: Hash,
) -> Transaction {
    let message = Message::new(instructions, Some(payer));
    let mut transaction = Transaction::new_unsigned(message);
    transaction.sign(signers, recent_blockhash);
    transaction
}

/// Solana chain port over a real (blocking) RPC client.
pub struct SolanaChainClient {
    config: SolanaChainConfig,
    client: RpcClient,
}

impl std::fmt::Debug for SolanaChainClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SolanaChainClient").finish_non_exhaustive()
    }
}

impl SolanaChainClient {
    /// Build the client from validated configuration. Construction
    /// performs no network call; the first network use happens on
    /// the first read or send.
    #[must_use]
    pub fn new(config: SolanaChainConfig) -> Self {
        let client = RpcClient::new_with_commitment(
            config.rpc_url().to_string(),
            CommitmentConfig::confirmed(),
        );
        Self { config, client }
    }

    /// The configured cluster URL, with the same sensitivity rule
    /// as [`SolanaChainConfig::rpc_url`]: never log it.
    #[must_use]
    pub fn rpc_url(&self) -> &str {
        self.config.rpc_url()
    }

    /// SOL balance of an account, in lamports.
    ///
    /// # Errors
    /// Returns [`SolanaChainError::InvalidPubkey`] for a malformed
    /// key and [`SolanaChainError::ProviderCallFailed`] on an RPC
    /// failure. No balance is ever invented.
    pub fn balance_lamports(&self, account: &str) -> Result<u64, SolanaChainError> {
        let pubkey = parse_pubkey(account)?;
        self.client
            .get_balance(&pubkey)
            .map_err(|_| SolanaChainError::ProviderCallFailed)
    }

    /// SPL token balance of a token account: the raw amount as a
    /// decimal string plus the mint decimals reported by the
    /// cluster, so callers never pass through a float.
    ///
    /// # Errors
    /// Same failure rules as [`Self::balance_lamports`].
    pub fn token_account_balance(
        &self,
        token_account: &str,
    ) -> Result<(String, u8), SolanaChainError> {
        let pubkey = parse_pubkey(token_account)?;
        let amount = self
            .client
            .get_token_account_balance(&pubkey)
            .map_err(|_| SolanaChainError::ProviderCallFailed)?;
        Ok((amount.amount, amount.decimals))
    }

    /// Confirmation counts for a batch of transaction signatures:
    /// one entry per input, `None` while the cluster has not seen
    /// the transaction, otherwise the confirmation count it reports
    /// (or `None` inside a seen status before finalization data is
    /// available, kept distinct by position only).
    ///
    /// # Errors
    /// Returns [`SolanaChainError::InvalidSignature`] for a
    /// malformed signature and [`SolanaChainError::ProviderCallFailed`]
    /// on an RPC failure.
    pub fn signature_confirmations(
        &self,
        signatures: &[&str],
    ) -> Result<Vec<Option<usize>>, SolanaChainError> {
        let mut parsed = Vec::with_capacity(signatures.len());
        for text in signatures {
            parsed.push(
                Signature::from_str(text.trim()).map_err(|_| SolanaChainError::InvalidSignature)?,
            );
        }
        let response = self
            .client
            .get_signature_statuses(&parsed)
            .map_err(|_| SolanaChainError::ProviderCallFailed)?;
        Ok(response
            .value
            .into_iter()
            .map(|status| status.and_then(|s| s.confirmations))
            .collect())
    }

    /// The latest blockhash from the cluster, for building a sweep.
    ///
    /// # Errors
    /// Returns [`SolanaChainError::ProviderCallFailed`] on failure.
    pub fn latest_blockhash(&self) -> Result<Hash, SolanaChainError> {
        self.client
            .get_latest_blockhash()
            .map_err(|_| SolanaChainError::ProviderCallFailed)
    }

    /// Build, sign (caller-owned signers) and send a transaction,
    /// waiting for confirmation. Returns the transaction signature.
    ///
    /// # Errors
    /// Returns [`SolanaChainError::SendFailed`] if the cluster
    /// rejects or fails to confirm the transaction.
    pub fn send_transaction(
        &self,
        payer: &Pubkey,
        instructions: &[Instruction],
        signers: &[&dyn Signer],
    ) -> Result<String, SolanaChainError> {
        let blockhash = self.latest_blockhash()?;
        let transaction = build_signed_transaction(payer, instructions, signers, blockhash);
        let signature = self
            .client
            .send_and_confirm_transaction(&transaction)
            .map_err(|_| SolanaChainError::SendFailed)?;
        Ok(signature.to_string())
    }

    /// Sweep `amount` of an SPL token between existing token
    /// accounts owned by `owner`. The owner signer is caller-owned.
    ///
    /// # Errors
    /// Fails closed on a zero amount, a malformed key, or a failed
    /// send.
    pub fn sweep_token(
        &self,
        source_token_account: &str,
        destination_token_account: &str,
        owner: &dyn Signer,
        amount: u64,
    ) -> Result<String, SolanaChainError> {
        if amount == 0 {
            return Err(SolanaChainError::InvalidAmount);
        }
        let source = parse_pubkey(source_token_account)?;
        let destination = parse_pubkey(destination_token_account)?;
        let instruction =
            spl_token_transfer_instruction(source, destination, owner.pubkey(), amount);
        self.send_transaction(&owner.pubkey(), &[instruction], &[owner])
    }

    /// Sweep lamports to `destination`. The payer signer is
    /// caller-owned.
    ///
    /// # Errors
    /// Fails closed on a zero amount, a malformed key, or a failed
    /// send.
    pub fn sweep_sol(
        &self,
        destination: &str,
        payer: &dyn Signer,
        lamports: u64,
    ) -> Result<String, SolanaChainError> {
        if lamports == 0 {
            return Err(SolanaChainError::InvalidAmount);
        }
        let destination = parse_pubkey(destination)?;
        let instruction = system_transfer_instruction(payer.pubkey(), destination, lamports);
        self.send_transaction(&payer.pubkey(), &[instruction], &[payer])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_keypair::Keypair;

    #[test]
    fn mainnet_and_bad_urls_fail_closed_without_echo() {
        assert_eq!(
            SolanaChainConfig::new("https://api.mainnet-beta.solana.com"),
            Err(SolanaChainError::MainnetRefused)
        );
        assert_eq!(
            SolanaChainConfig::new(""),
            Err(SolanaChainError::EmptyRpcUrl)
        );
        assert_eq!(
            SolanaChainConfig::new("ftp://devnet.example.invalid"),
            Err(SolanaChainError::UnsupportedRpcUrlScheme)
        );
        let error = SolanaChainConfig::new("https://api.mainnet-beta.solana.com").unwrap_err();
        assert!(!error.to_string().contains("mainnet-beta.solana.com"));
    }

    #[test]
    fn devnet_client_constructs_without_network_call() {
        // Port 9 (discard) on loopback: a construction-time network
        // call would fail or hang; building must succeed locally.
        let config = SolanaChainConfig::new("http://127.0.0.1:9/devnet").unwrap();
        let client = SolanaChainClient::new(config);
        assert_eq!(client.rpc_url(), "http://127.0.0.1:9/devnet");
        let config = SolanaChainConfig::new(" https://api.devnet.solana.com ").unwrap();
        assert_eq!(config.rpc_url(), "https://api.devnet.solana.com");
    }

    #[test]
    fn spl_transfer_instruction_matches_the_wire_format() {
        let source = Pubkey::new_unique();
        let destination = Pubkey::new_unique();
        let owner = Pubkey::new_unique();
        let instruction = spl_token_transfer_instruction(source, destination, owner, 1_000_000);
        assert_eq!(instruction.program_id.to_string(), TOKEN_PROGRAM);
        let mut expected = vec![3u8];
        expected.extend_from_slice(&1_000_000u64.to_le_bytes());
        assert_eq!(instruction.data, expected);
        assert_eq!(instruction.accounts.len(), 3);
        assert_eq!(instruction.accounts[0].pubkey, source);
        assert_eq!(instruction.accounts[1].pubkey, destination);
        assert_eq!(instruction.accounts[2].pubkey, owner);
        assert!(instruction.accounts[2].is_signer);
    }

    #[test]
    fn system_transfer_instruction_matches_the_wire_format() {
        let from = Pubkey::new_unique();
        let to = Pubkey::new_unique();
        let instruction = system_transfer_instruction(from, to, 42);
        assert_eq!(instruction.program_id.to_string(), SYSTEM_PROGRAM);
        let mut expected = Vec::new();
        expected.extend_from_slice(&2u32.to_le_bytes());
        expected.extend_from_slice(&42u64.to_le_bytes());
        assert_eq!(instruction.data, expected);
    }

    #[test]
    fn ata_derivation_is_deterministic_and_create_ix_is_well_formed() {
        let owner = Pubkey::new_unique();
        let mint = Pubkey::new_unique();
        let first = associated_token_address(&owner, &mint);
        assert_eq!(first, associated_token_address(&owner, &mint));
        assert_ne!(first, associated_token_address(&mint, &owner));
        let payer = Pubkey::new_unique();
        let instruction = create_associated_token_account_instruction(payer, owner, mint);
        assert_eq!(instruction.program_id.to_string(), ATA_PROGRAM);
        assert!(instruction.data.is_empty());
        assert_eq!(instruction.accounts[1].pubkey, first);
        assert_eq!(instruction.accounts.len(), 7);
    }

    #[test]
    fn transaction_builds_and_signs_offline_with_caller_keypair() {
        let payer = Keypair::new();
        let destination = Pubkey::new_unique();
        let instruction = system_transfer_instruction(payer.pubkey(), destination, 500_000);
        let transaction =
            build_signed_transaction(&payer.pubkey(), &[instruction], &[&payer], Hash::default());
        assert_eq!(transaction.signatures.len(), 1);
        assert!(transaction.verify().is_ok());
    }

    /// Live devnet proof (not run in CI): a balance read and a
    /// blockhash fetch against the public devnet endpoint must
    /// succeed. No airdrop is requested (that would need a faucet
    /// account/session), so the funded sweep leg stops here.
    #[test]
    #[ignore = "live devnet call; run manually with --ignored"]
    fn live_devnet_reads_succeed() {
        let config = SolanaChainConfig::new("https://api.devnet.solana.com").unwrap();
        let client = SolanaChainClient::new(config);
        let account = Pubkey::new_unique().to_string();
        // Any returned value proves the read; the exact balance of
        // a fresh key is not asserted because endpoint behaviour
        // (public devnet versus a local simulator) differs.
        let _balance = client.balance_lamports(&account).unwrap();
        let _blockhash = client.latest_blockhash().unwrap();
        assert_eq!(
            client
                .signature_confirmations(&[&Signature::default().to_string()])
                .unwrap(),
            vec![None]
        );
    }

    /// Live funded sweep proof (not run in CI): the funded leg
    /// the read-only live test above stops short of. The signer
    /// arrives only as a keypair file path in a shell environment
    /// variable at run time; the file itself is never committed
    /// and its contents are never printed. The flow is the
    /// module's own sweep path against the public devnet
    /// endpoint: read the balance, sweep through the caller-owned
    /// signer, then poll until the cluster reports confirmations
    /// for the sweep signature.
    ///
    /// Amount rule: an explicit amount variable wins; otherwise
    /// the proof sweeps 500,000,000 lamports when the balance is
    /// at least 1,000,000,000 lamports, and half the balance
    /// below that, mirroring the funded-proof preparation report.
    #[test]
    #[ignore = "live funded devnet sweep; run manually with --ignored"]
    fn live_funded_sweep_proof() {
        let keypair_path = std::env::var("SWEEPROUTE_SOL_SIGNER_FILE")
            .expect("SWEEPROUTE_SOL_SIGNER_FILE must be set in the shell");
        let destination = std::env::var("SWEEPROUTE_SOL_SWEEP_DESTINATION")
            .expect("SWEEPROUTE_SOL_SWEEP_DESTINATION must be set in the shell");
        let rpc_url = std::env::var("SWEEPROUTE_SOL_CLUSTER_URL")
            .unwrap_or_else(|_| "https://api.devnet.solana.com".to_string());

        let config = SolanaChainConfig::new(&rpc_url).unwrap();
        let client = SolanaChainClient::new(config);
        let payer = solana_keypair::read_keypair_file(&keypair_path)
            .expect("signer file must hold a Solana CLI JSON keypair");
        let funded = payer.pubkey().to_string();
        if let Ok(expected) = std::env::var("SWEEPROUTE_SOL_EXPECTED_ADDRESS") {
            assert_eq!(funded, expected, "funded account mismatch");
        }
        println!("funded account: {funded}");

        let balance = client.balance_lamports(&funded).unwrap();
        println!("confirmed balance: {balance} lamports");
        assert!(
            balance >= 100_000_000,
            "devnet funding must reach 100,000,000 lamports, got {balance}"
        );
        let amount = match std::env::var("SWEEPROUTE_SOL_SWEEP_LAMPORTS") {
            Ok(text) => text
                .trim()
                .parse()
                .expect("live amount must be a whole number"),
            Err(_) if balance >= 1_000_000_000 => 500_000_000,
            Err(_) => balance / 2,
        };

        let signature = client.sweep_sol(&destination, &payer, amount).unwrap();
        println!("sweep signature: {signature}");

        let parsed_signature = Signature::from_str(&signature).expect("sweep signature must parse");

        // Poll for finalized commitment (not `confirmations`, which
        // Solana RPC clears to `None` once a transaction is rooted)
        // with exponential backoff (2s -> 30s cap) for up to 15 minutes.
        let poll_window = std::time::Duration::from_secs(900);
        let max_backoff = std::time::Duration::from_secs(30);
        let mut backoff = std::time::Duration::from_secs(2);
        let deadline = std::time::Instant::now() + poll_window;
        let mut last_rpc_error: Option<String> = None;
        let mut finalized = false;

        loop {
            match client
                .client
                .get_signature_status_with_commitment_and_history(
                    &parsed_signature,
                    CommitmentConfig::finalized(),
                    true,
                ) {
                Ok(Some(Ok(()))) => {
                    finalized = true;
                    break;
                }
                Ok(Some(Err(err))) => {
                    panic!("sweep finalized with transaction error: {err:?}");
                }
                Ok(None) => {
                    last_rpc_error = None;
                }
                Err(err) => {
                    last_rpc_error = Some(err.to_string());
                }
            }

            let now = std::time::Instant::now();
            if now >= deadline {
                break;
            }
            let sleep_for = backoff.min(deadline - now);
            std::thread::sleep(sleep_for);
            backoff = (backoff * 2).min(max_backoff);
        }

        assert!(
            finalized,
            "sweep must reach finalized commitment within {}s (last rpc error: {:?})",
            poll_window.as_secs(),
            last_rpc_error
        );
        println!("sweep finalized on cluster: {signature}");
    }

    #[test]
    fn zero_amounts_and_bad_keys_fail_closed() {
        let config = SolanaChainConfig::new("https://api.devnet.solana.com").unwrap();
        let client = SolanaChainClient::new(config);
        assert_eq!(
            client.balance_lamports("not-a-pubkey"),
            Err(SolanaChainError::InvalidPubkey)
        );
        assert_eq!(
            client.signature_confirmations(&["not-a-signature"]),
            Err(SolanaChainError::InvalidSignature)
        );
        let owner = Keypair::new();
        assert_eq!(
            client.sweep_token(
                &Pubkey::new_unique().to_string(),
                &Pubkey::new_unique().to_string(),
                &owner,
                0
            ),
            Err(SolanaChainError::InvalidAmount)
        );
        assert_eq!(
            client.sweep_sol(&Pubkey::new_unique().to_string(), &owner, 0),
            Err(SolanaChainError::InvalidAmount)
        );
    }
}
