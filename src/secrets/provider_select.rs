//! Live provider selection: exactly one writable provider per
//! process, built through `validate_provider_selection`.

use std::sync::Arc;

use secrecy::SecretString;

use super::{validate_provider_selection, EncryptedFileSecretProvider, SecretProvider};

/// The ONE live secret provider selected for this process. Exactly
/// one variant is constructed at startup: selecting `openbao` never
/// also constructs the file provider (and vice versa), an unknown or
/// combined selection fails closed in `validate_provider_selection`,
/// and there is no plain-value fallback provider.
pub enum SelectedSecretProvider {
    EncryptedFile(Arc<EncryptedFileSecretProvider>),
    #[cfg(feature = "secret-openbao")]
    OpenBao(Arc<crate::openbao::OpenBaoProvider>),
}

impl SelectedSecretProvider {
    pub fn as_provider(&self) -> &dyn SecretProvider {
        match self {
            Self::EncryptedFile(provider) => provider.as_ref(),
            #[cfg(feature = "secret-openbao")]
            Self::OpenBao(provider) => provider.as_ref(),
        }
    }

    pub fn trait_object(&self) -> Arc<dyn SecretProvider> {
        match self {
            Self::EncryptedFile(provider) => provider.clone(),
            #[cfg(feature = "secret-openbao")]
            Self::OpenBao(provider) => provider.clone(),
        }
    }

    /// The concrete file provider, present only when it is the
    /// selected provider (file-only startup tools refuse otherwise).
    /// Without `secret-openbao` the file provider is the only variant,
    /// so the `Option` looks unnecessary to clippy in that build only.
    #[allow(clippy::unnecessary_wraps)]
    pub fn file_provider(&self) -> Option<Arc<EncryptedFileSecretProvider>> {
        match self {
            Self::EncryptedFile(provider) => Some(provider.clone()),
            #[cfg(feature = "secret-openbao")]
            Self::OpenBao(_) => None,
        }
    }
}

/// Builds exactly the provider named by the `SECRET_PROVIDER`
/// selection value (default: encrypted-file) through
/// `validate_provider_selection`. This is the only construction path
/// `main` uses for the live provider. The selection value is passed
/// in by the caller (`secrets::provider_from_env`) so this module
/// performs no direct environment access of its own.
pub fn provider_from_selection(selection: Option<&str>) -> Result<SelectedSecretProvider, String> {
    validate_provider_selection(selection)?;
    match selection.map(str::trim) {
        Some("openbao") => {
            #[cfg(feature = "secret-openbao")]
            {
                Ok(SelectedSecretProvider::OpenBao(Arc::new(
                    crate::openbao::OpenBaoProvider::from_env()?,
                )))
            }
            #[cfg(not(feature = "secret-openbao"))]
            {
                Err(
                    "SECRET_PROVIDER=openbao but that provider was not compiled in (fail-closed)"
                        .to_string(),
                )
            }
        }
        _ => Ok(SelectedSecretProvider::EncryptedFile(Arc::new(
            EncryptedFileSecretProvider::from_env()?,
        ))),
    }
}

/// Provider-agnostic live canary through the trait: store a random
/// value, read it back verified by fingerprint, delete it. Used for
/// providers without a storage-specific canary (OpenBao); the file
/// provider keeps its own canary, which also proves the value is
/// absent from the on-disk bytes.
pub fn provider_canary(provider: &dyn SecretProvider) -> Result<String, String> {
    let name = format!("canary-{}", crate::auth::random_hex(8));
    let value = SecretString::from(crate::auth::random_hex(32));
    let (reference, fingerprint) = provider.put(&name, &value)?;
    let verified = provider.get_verified(&reference, &fingerprint);
    provider.delete(&reference)?;
    verified?;
    Ok(fingerprint)
}
