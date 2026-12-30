//! Email outbox sender (feature `email-outbox`, off by
//! default): the lettre-based SMTP client the `SendEmailOutbox`
//! job drains through.
//!
//! Library: lettre `=0.11.27` per the MVP2 library report
//! (default-features off; `builder`, `smtp-transport`,
//! `rustls`, `aws-lc-rs`, `rustls-platform-verifier`) — pure
//! Rust TLS, no native-tls/openssl in the tree. Everything
//! except the templates and the outbox drain is the
//! library's work.
//!
//! Provider rule: there is exactly ONE operator-configured
//! provider. Its full configuration (host, port, credentials,
//! from address, TLS mode) is a JSON document held by the
//! secret manager; the central config carries only its
//! `secret://` reference (`EMAIL_PROVIDER_SECRET_REF`). The
//! credential is resolved once at startup into [`EmailSender`],
//! is never logged, never stored in the database, and send
//! errors are reduced to a category word before they are
//! recorded anywhere — a provider response can quote back
//! anything, so it is never persisted.
//!
//! Templates are plain placeholder rendering in this module
//! (the library report found no template engine justified):
//! `payment_received`, `allowance_low` and `password_reset`
//! (story U1; the reset token travels only inside this email).

use std::sync::{Arc, OnceLock};

use lettre::{
    message::header::ContentType,
    transport::smtp::{
        authentication::Credentials,
        client::{Tls, TlsParameters},
    },
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};
use secrecy::ExposeSecret;
use serde::Deserialize;

use crate::db::{EmailOutboxRecord, NodeDb};
use crate::secrets::{SecretProvider, SecretRef};

/// Why an email operation failed. The variants are categories
/// on purpose: they are what `email_outbox.last_error` stores
/// and what the job error carries, so no provider text (and no
/// credential) can leak through an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailError {
    /// No provider reference configured, or it did not resolve.
    NotConfigured,
    /// The provider document is not the expected JSON shape.
    InvalidProviderConfig,
    /// A message could not be built (bad address or template).
    Build,
    /// The SMTP transport failed before acceptance.
    Transport,
    /// The SMTP server refused the message.
    Refused,
    /// The database step of the drain failed.
    Db,
}

impl EmailError {
    /// The sanitised category word stored on the outbox row.
    #[must_use]
    pub fn category(self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::InvalidProviderConfig => "invalid_provider_config",
            Self::Build => "build",
            Self::Transport => "transport",
            Self::Refused => "refused",
            Self::Db => "db",
        }
    }
}

impl std::fmt::Display for EmailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "email error: {}", self.category())
    }
}

impl std::error::Error for EmailError {}

/// The provider document, exactly as stored in the secret
/// manager. This struct never appears in a log line or a
/// database row.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProviderDocument {
    host: String,
    port: u16,
    username: String,
    password: String,
    from_address: String,
    from_name: Option<String>,
    /// `tls` (implicit TLS), `starttls` (required STARTTLS) or
    /// `none` (plain, for a local test server only).
    tls: String,
}

/// The configured sender: a built lettre transport plus the
/// From identity. Built once at startup by
/// [`EmailSender::from_settings`].
pub struct EmailSender {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from_address: String,
    from_name: Option<String>,
}

static SENDER: OnceLock<Arc<EmailSender>> = OnceLock::new();

/// Install the process sender (called by `main` once, when the
/// feature and the jobs module are enabled and a provider is
/// configured). The first install wins.
pub fn install(sender: Arc<EmailSender>) {
    let _ = SENDER.set(sender);
}

/// The installed sender, if a provider was configured.
#[must_use]
pub fn sender() -> Option<Arc<EmailSender>> {
    SENDER.get().cloned()
}

/// Resolve the ONE provider from its secret:// reference and
/// install it (called by `main` before the jobs worker starts).
/// The credential value is never logged; a resolution failure
/// logs the error category only and leaves the sender
/// uninstalled, so email jobs fail honestly instead of
/// pretending to send.
pub fn init_from_settings(provider: &dyn SecretProvider) {
    match EmailSender::from_settings(provider) {
        Ok(Some(sender)) => {
            install(Arc::new(sender));
            tracing::info!("email outbox: provider configured");
        }
        Ok(None) => {
            tracing::info!(
                "email outbox: no provider configured; email jobs will fail until one is"
            );
        }
        Err(error) => {
            tracing::error!(error = %error, "email outbox: provider configuration failed");
        }
    }
}

impl EmailSender {
    /// Build the sender from the central config's provider
    /// reference, resolved through the secret manager. Returns
    /// `Ok(None)` when no reference is configured (the feature
    /// stays inert), and an error category when a configured
    /// reference cannot be resolved or parsed — startup logs
    /// the category only.
    pub fn from_settings(provider: &dyn SecretProvider) -> Result<Option<Self>, EmailError> {
        let Some(reference_raw) = crate::config::settings().email_provider_secret_ref.clone()
        else {
            return Ok(None);
        };
        let reference = SecretRef::parse(&reference_raw).map_err(|_| EmailError::NotConfigured)?;
        let secret = provider
            .get(&reference)
            .map_err(|_| EmailError::NotConfigured)?;
        let document: ProviderDocument = serde_json::from_str(secret.expose_secret())
            .map_err(|_| EmailError::InvalidProviderConfig)?;
        Self::from_document(&document).map(Some)
    }

    fn from_document(document: &ProviderDocument) -> Result<Self, EmailError> {
        let credentials = Credentials::new(document.username.clone(), document.password.clone());
        // lettre's async transport starts from `builder_dangerous`
        // (no TLS by default); the TLS mode is then pinned
        // explicitly per mode below, exactly as lettre's own
        // `relay` / `starttls_relay` constructors build theirs.
        let builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&document.host)
            .port(document.port)
            .credentials(credentials);
        let builder = match document.tls.as_str() {
            "tls" => {
                let parameters =
                    TlsParameters::new(document.host.clone()).map_err(|_| EmailError::Build)?;
                builder.tls(Tls::Wrapper(parameters))
            }
            "starttls" => {
                let parameters =
                    TlsParameters::new(document.host.clone()).map_err(|_| EmailError::Build)?;
                builder.tls(Tls::Required(parameters))
            }
            "none" => builder,
            _ => return Err(EmailError::InvalidProviderConfig),
        };
        Ok(Self {
            transport: builder.build(),
            from_address: document.from_address.clone(),
            from_name: document.from_name.clone(),
        })
    }

    /// Send one rendered message. Acceptance by the provider
    /// is the only success; every failure is a category.
    async fn send(&self, to: &str, subject: &str, body: &str) -> Result<(), EmailError> {
        let from = match &self.from_name {
            Some(name) => format!("{name} <{}>", self.from_address),
            None => self.from_address.clone(),
        };
        let message = Message::builder()
            .from(from.parse().map_err(|_| EmailError::Build)?)
            .to(to.parse().map_err(|_| EmailError::Build)?)
            .subject(subject.to_string())
            .header(ContentType::TEXT_PLAIN)
            .body(body.to_string())
            .map_err(|_| EmailError::Build)?;
        match self.transport.send(message).await {
            Ok(response) => {
                if response.is_positive() {
                    Ok(())
                } else {
                    Err(EmailError::Refused)
                }
            }
            Err(error) => {
                if error.is_response() {
                    Err(EmailError::Refused)
                } else {
                    Err(EmailError::Transport)
                }
            }
        }
    }
}

fn param<'a>(params: &'a serde_json::Value, key: &str) -> &'a str {
    params
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("-")
}

/// Render one template into (subject, body). Plain placeholder
/// substitution only; an unknown template or a missing
/// recipient is a build error, never a half-rendered send.
pub fn render_template(record: &EmailOutboxRecord) -> Result<(String, String), EmailError> {
    if record.recipient.trim().is_empty() || !record.recipient.contains('@') {
        return Err(EmailError::Build);
    }
    let params = &record.params;
    match record.template.as_str() {
        "payment_received" => Ok((
            format!("Payment received: {}", param(params, "orderId")),
            format!(
                "A payment was received.\n\nOrder: {}\nInvoice: {}\nAmount: {} {}\nRail: {}\n",
                param(params, "orderId"),
                param(params, "invoiceId"),
                param(params, "amount"),
                param(params, "currency"),
                param(params, "rail"),
            ),
        )),
        "password_reset" => Ok((
            "Reset your SweepRoute password".to_string(),
            format!(
                "A password reset was requested for this operator account.\n\nOpen your node, go to the sign-in screen, choose \"Forgot password\", and enter this reset code:\n\n{}\n\nOr open this path on your node: {}\n\nThe code works once and expires in {} minutes. If you did not request it, ignore this email — your password has not changed.\n",
                param(params, "token"),
                param(params, "resetPath"),
                param(params, "expiresMinutes"),
            ),
        )),
        "allowance_low" => Ok((
            format!("Fee allowance low: {}", param(params, "walletId")),
            format!(
                "The fee-pull allowance on a main wallet is running low.\n\nWallet: {}\nRemaining: {} minor units\nCap: {} minor units\nNew fiat invoice creation pauses when the allowance reaches zero; in-flight invoices still complete.\n",
                param(params, "walletId"),
                param(params, "remainingMinor"),
                param(params, "capMinor"),
            ),
        )),
        _ => Err(EmailError::Build),
    }
}

/// Drain one batch of the outbox through the sender. Each row
/// is marked sent only after provider acceptance; a failed row
/// stays pending with its error category recorded, and the run
/// returns that failure so the apalis job is marked failed and
/// retried by the job machinery — never reported as success.
pub async fn drain_outbox(
    db: &NodeDb,
    sender: &EmailSender,
    limit: i64,
) -> Result<u64, EmailError> {
    let rows = db
        .claim_email_outbox(limit)
        .await
        .map_err(|_| EmailError::Db)?;
    let mut sent = 0_u64;
    let mut first_failure: Option<EmailError> = None;
    for row in &rows {
        let outcome = match render_template(row) {
            Ok((subject, body)) => sender.send(&row.recipient, &subject, &body).await,
            Err(error) => Err(error),
        };
        match outcome {
            Ok(()) => {
                db.mark_email_sent(row.id)
                    .await
                    .map_err(|_| EmailError::Db)?;
                sent += 1;
            }
            Err(error) => {
                let _ = db.mark_email_failed(row.id, error.category()).await;
                first_failure = first_failure.or(Some(error));
            }
        }
    }
    match first_failure {
        Some(error) => Err(error),
        None => Ok(sent),
    }
}

/// The `SendEmailOutbox` job body: drain through the installed
/// sender. With no provider configured the job fails honestly
/// (rows stay pending) instead of pretending to send.
pub async fn run_send_job(db: &NodeDb) -> Result<u64, EmailError> {
    let Some(sender) = sender() else {
        return Err(EmailError::NotConfigured);
    };
    drain_outbox(db, &sender, 25).await
}

#[cfg(test)]
mod tests;
