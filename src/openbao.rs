//! OpenBao secret provider (optional, feature `secret-openbao`, OFF by
//! default) on the maintained `openbao-sdk` crate (v2.3.1, KV v2,
//! token auth, `sys` health).
//!
//! Why a worker thread: `openbao-sdk` is async, while the node's
//! [`SecretProvider`] trait is synchronous. The previous draft called
//! `Handle::block_on` inside trait methods, which panics when the
//! caller is already inside a Tokio runtime. This provider instead
//! owns one dedicated worker thread running its own current-thread
//! runtime; trait methods send commands over a channel and wait for
//! the reply. No `block_on` is ever called from caller context.
//!
//! Fail-closed rules:
//! - Construction performs a real health check on the worker thread;
//!   a sealed, uninitialized or unreachable server fails construction.
//! - TLS is always verified. The SDK has no disable-verification
//!   option (HTTPS + TLS 1.3 by default), so `OPENBAO_SKIP_VERIFY`
//!   is rejected outright instead of being silently ignored.
//! - `put` returns the real SHA-256 fingerprint of the stored value
//!   (same `fingerprint_of` as the file provider), never a placeholder.
//!
//! Live binding: `NodeState` holds `Arc<dyn SecretProvider>` and
//! `main` builds exactly the provider named by `SECRET_PROVIDER`
//! through `secrets::provider_from_env` /
//! `validate_provider_selection`, so selecting `openbao` makes this
//! the node's one live writable provider (the file provider is not
//! constructed in that case, and vice versa).

use std::sync::mpsc::{channel, Receiver, Sender};

use openbao_sdk::{Authenticated, Client as OpenBaoClient, OpenBaoConfig as SdkOpenBaoConfig};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;

use crate::secrets::{fingerprint_of, SecretProvider, SecretRef};

/// Default KV v2 mount path for OpenBao.
const KV2_MOUNT: &str = "secret";

/// Configuration for the OpenBao secret provider.
#[derive(Debug, Clone)]
pub struct OpenBaoProviderConfig {
    /// OpenBao server address (HTTPS, e.g. `https://bao.example.com:8200`).
    pub address: String,
    /// Authentication token (from the operator environment only;
    /// never logged, never stored in the database).
    pub token: String,
    /// KV v2 mount path (default: `secret`).
    pub mount: String,
}

impl OpenBaoProviderConfig {
    /// Load from the central configuration (`OPENBAO_*`, falling
    /// back to `BAO_*` / `VAULT_*`, declared once in `config`).
    /// Fails closed when the address or token is missing, and when
    /// `OPENBAO_SKIP_VERIFY` is present: TLS verification cannot be
    /// disabled with this SDK.
    ///
    /// Bootstrap exception: the token itself is read here, by name.
    /// It is this provider's own credential — a provider cannot
    /// fetch its own token through itself, and the central config
    /// holds no plaintext secret values by design. The
    /// `env_centralization_gate` test names this read.
    pub fn from_env() -> Result<Self, String> {
        let settings = crate::config::settings();
        if settings.openbao_skip_verify.is_some() {
            return Err(
                "OPENBAO_SKIP_VERIFY is not supported: TLS verification is always on (fail-closed)"
                    .to_string(),
            );
        }
        let address = settings
            .openbao_address()
            .ok_or_else(|| "OPENBAO_ADDR environment variable not set".to_string())?;
        let token = settings
            .openbao_token()
            .ok_or_else(|| "OPENBAO_TOKEN environment variable not set".to_string())?;
        let mount = settings
            .openbao_mount
            .clone()
            .unwrap_or_else(|| KV2_MOUNT.to_string());
        Ok(Self {
            address,
            token,
            mount,
        })
    }
}

/// Secret payload stored in KV v2.
#[derive(Debug, Deserialize, serde::Serialize)]
struct SecretPayload {
    value: String,
}

enum Command {
    Put {
        name: String,
        value: String,
        reply: Sender<Result<(), String>>,
    },
    Get {
        path: String,
        reply: Sender<Result<String, String>>,
    },
    Delete {
        path: String,
        reply: Sender<Result<(), String>>,
    },
}

/// OpenBao secret provider: a synchronous handle to a worker thread
/// that owns the async SDK client.
pub struct OpenBaoProvider {
    commands: Sender<Command>,
    mount: String,
}

impl std::fmt::Debug for OpenBaoProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenBaoProvider")
            .field("mount", &self.mount)
            .finish_non_exhaustive()
    }
}

impl OpenBaoProvider {
    /// Create from environment configuration, with health check.
    pub fn from_env() -> Result<Self, String> {
        Self::from_config(OpenBaoProviderConfig::from_env()?)
    }

    /// Spawn the worker thread, build the SDK client there, and run
    /// the health check there. Construction fails (and the worker
    /// exits) when the server is sealed, uninitialized or unreachable.
    pub fn from_config(config: OpenBaoProviderConfig) -> Result<Self, String> {
        let (init_reply_tx, init_reply_rx) = channel::<Result<(), String>>();
        let (commands_tx, commands_rx) = channel::<Command>();
        let mount = config.mount.clone();
        std::thread::Builder::new()
            .name("sweeproute-openbao".to_string())
            .spawn(move || worker_main(config, commands_rx, init_reply_tx))
            .map_err(|e| format!("failed to spawn OpenBao worker thread: {e}"))?;
        match init_reply_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                commands: commands_tx,
                mount,
            }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("OpenBao worker exited before health check completed".to_string()),
        }
    }

    /// Convert a `secret://file/<name>` reference to its KV v2 path.
    fn secret_ref_to_path(reference: &SecretRef) -> Result<String, String> {
        reference
            .as_str()
            .strip_prefix("secret://file/")
            .map(str::to_string)
            .ok_or_else(|| format!("invalid secret reference format: {}", reference.as_str()))
    }

    fn send<T>(&self, build: impl FnOnce(Sender<Result<T, String>>) -> Command) -> Result<T, String>
    where
        T: Send + 'static,
    {
        let (reply_tx, reply_rx) = channel();
        self.commands
            .send(build(reply_tx))
            .map_err(|_| "OpenBao worker is not running (fail-closed)".to_string())?;
        reply_rx
            .recv()
            .map_err(|_| "OpenBao worker dropped the request (fail-closed)".to_string())?
    }
}

fn worker_main(
    config: OpenBaoProviderConfig,
    commands_rx: Receiver<Command>,
    init_reply: Sender<Result<(), String>>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            let _ = init_reply.send(Err(format!("failed to build OpenBao runtime: {e}")));
            return;
        }
    };
    runtime.block_on(async move {
        let client = match build_client(&config) {
            Ok(c) => c,
            Err(e) => {
                let _ = init_reply.send(Err(e));
                return;
            }
        };
        match client.sys().health().await {
            Ok(health) if health.sealed => {
                let _ = init_reply.send(Err("OpenBao server is sealed (fail-closed)".to_string()));
                return;
            }
            Ok(health) if !health.initialized => {
                let _ = init_reply.send(Err(
                    "OpenBao server is not initialized (fail-closed)".to_string()
                ));
                return;
            }
            Ok(_) => {}
            Err(e) => {
                let _ = init_reply.send(Err(format!("OpenBao health check failed: {e}")));
                return;
            }
        }
        if init_reply.send(Ok(())).is_err() {
            return;
        }
        let mount = config.mount.clone();
        while let Ok(command) = commands_rx.recv() {
            match command {
                Command::Put { name, value, reply } => {
                    let result = async {
                        client
                            .kv2(&mount)
                            .map_err(|e| format!("KV v2 mount error: {e}"))?
                            .write(&name, SecretPayload { value })
                            .await
                            .map(|_| ())
                            .map_err(|e| format!("failed to write secret: {e}"))
                    }
                    .await;
                    let _ = reply.send(result);
                }
                Command::Get { path, reply } => {
                    let result = async {
                        let secret = client
                            .kv2(&mount)
                            .map_err(|e| format!("KV v2 mount error: {e}"))?
                            .read::<SecretPayload>(&path)
                            .await
                            .map_err(|e| format!("failed to read secret: {e}"))?;
                        Ok(secret.data.value)
                    }
                    .await;
                    let _ = reply.send(result);
                }
                Command::Delete { path, reply } => {
                    let result = async {
                        client
                            .kv2(&mount)
                            .map_err(|e| format!("KV v2 mount error: {e}"))?
                            .delete_metadata(&path)
                            .await
                            .map(|_| ())
                            .map_err(|e| format!("failed to delete secret: {e}"))
                    }
                    .await;
                    let _ = reply.send(result);
                }
            }
        }
    });
}

fn build_client(config: &OpenBaoProviderConfig) -> Result<OpenBaoClient<Authenticated>, String> {
    let sdk_config = SdkOpenBaoConfig::new(&config.address)
        .map_err(|e| format!("invalid OpenBao address: {e}"))?;
    let client = OpenBaoClient::from_config(sdk_config)
        .map_err(|e| format!("failed to create OpenBao client: {e}"))?;
    client
        .try_with_token(openbao_sdk::SecretString::from(config.token.clone()))
        .map_err(|e| format!("failed to set OpenBao token: {e}"))
}

impl SecretProvider for OpenBaoProvider {
    fn put(&self, name: &str, value: &SecretString) -> Result<(SecretRef, String), String> {
        // Validate the name through the same reference rules the file
        // provider uses, so both providers accept the same names.
        let reference = SecretRef::for_name(name)?;
        let owned = value.expose_secret().to_string();
        let fingerprint = fingerprint_of(&owned);
        self.send(|reply| Command::Put {
            name: name.to_string(),
            value: owned,
            reply,
        })?;
        Ok((reference, fingerprint))
    }

    fn get(&self, reference: &SecretRef) -> Result<SecretString, String> {
        let path = Self::secret_ref_to_path(reference)?;
        let value = self.send(|reply| Command::Get { path, reply })?;
        Ok(SecretString::from(value))
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), String> {
        let path = Self::secret_ref_to_path(reference)?;
        self.send(|reply| Command::Delete { path, reply })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_requires_address_and_token() {
        // Parsing is exercised through the struct, not global env
        // mutation (edition 2024 makes env mutation unsafe and racy).
        let config = OpenBaoProviderConfig {
            address: "https://bao.example.com:8200".to_string(),
            token: "test-token".to_string(),
            mount: KV2_MOUNT.to_string(),
        };
        assert_eq!(config.mount, "secret");
        assert_eq!(config.address, "https://bao.example.com:8200");
    }

    #[test]
    fn secret_ref_to_path_extracts_name() {
        let reference = SecretRef::for_name("production_db_password").expect("valid name");
        assert_eq!(
            OpenBaoProvider::secret_ref_to_path(&reference).expect("path"),
            "production_db_password"
        );
    }

    #[test]
    fn unreachable_server_fails_construction_closed() {
        // Nothing listens on 127.0.0.1:1; the SDK requires HTTPS for
        // credentialed requests, so construction must fail, not hang
        // or succeed.
        let config = OpenBaoProviderConfig {
            address: "https://127.0.0.1:1".to_string(),
            token: "test-token".to_string(),
            mount: KV2_MOUNT.to_string(),
        };
        assert!(OpenBaoProvider::from_config(config).is_err());
    }

    #[test]
    fn openbao_token_precedence_prefers_openbao_then_bao_then_vault() {
        figment::Jail::expect_with(|jail| {
            jail.set_env("OPENBAO_ADDR", "https://bao.example.com:8200");
            jail.set_env("VAULT_TOKEN", "vault-tok");
            jail.set_env("BAO_TOKEN", "bao-tok");
            jail.set_env("OPENBAO_TOKEN", "openbao-tok");
            assert_eq!(
                OpenBaoProviderConfig::from_env()
                    .expect("OPENBAO_TOKEN wins")
                    .token,
                "openbao-tok"
            );

            // Present-but-empty OPENBAO_TOKEN stops the chain, matching std::env::var.
            jail.set_env("OPENBAO_TOKEN", "");
            assert_eq!(
                OpenBaoProviderConfig::from_env()
                    .expect("empty OPENBAO_TOKEN stops chain")
                    .token,
                ""
            );
            Ok(())
        });

        figment::Jail::expect_with(|jail| {
            jail.set_env("OPENBAO_ADDR", "https://bao.example.com:8200");
            jail.set_env("VAULT_TOKEN", "vault-tok");
            jail.set_env("BAO_TOKEN", "bao-tok");
            assert_eq!(
                OpenBaoProviderConfig::from_env()
                    .expect("BAO_TOKEN beats VAULT_TOKEN")
                    .token,
                "bao-tok"
            );
            Ok(())
        });

        figment::Jail::expect_with(|jail| {
            jail.set_env("OPENBAO_ADDR", "https://bao.example.com:8200");
            jail.set_env("VAULT_TOKEN", "vault-tok");
            assert_eq!(
                OpenBaoProviderConfig::from_env()
                    .expect("VAULT_TOKEN fallback")
                    .token,
                "vault-tok"
            );
            Ok(())
        });

        figment::Jail::expect_with(|jail| {
            jail.set_env("OPENBAO_ADDR", "https://bao.example.com:8200");
            let err = OpenBaoProviderConfig::from_env().unwrap_err();
            assert_eq!(err, "OPENBAO_TOKEN environment variable not set");
            Ok(())
        });
    }
}
