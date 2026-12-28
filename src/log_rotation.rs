//! Rolling file log writer (feature `log-rotation`, off by default:
//! no file appender, no `tracing-appender` dependency and no change
//! to the existing stdout logging in a default or minimal build).
//!
//! Library: `tracing-appender =0.2.6` (MIT OR Apache-2.0), the
//! rolling-file companion crate of the `tracing-subscriber` stack
//! this node already uses. Rotation is entirely the library's:
//! a daily [`Rotation`](tracing_appender::rolling::Rotation) appender
//! plus its non-blocking writer. This module is thin glue only —
//! config validation and fail-closed construction — and contains no
//! hand-rolled rotation, naming or retention code.
//!
//! Fail-closed contract: [`build_log_writer`] returns an error when
//! the configured directory cannot be used (the library refuses to
//! create its log file there, for example when the path is a regular
//! file or is not writable). The caller must treat that error like
//! any other startup failure and must not fall back to silently
//! dropping file logs.
//!
//! Lifetime contract: the returned [`LogRotationGuard`] owns the
//! non-blocking worker. Hold it for the whole process lifetime —
//! dropping it flushes buffered log lines and stops the worker, so
//! logs written after the drop can be lost.

use std::fmt;
use std::path::PathBuf;

use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};

/// Default file-name prefix for rotated log files. The library
/// appends the daily date and the `.log` suffix to it.
pub const DEFAULT_LOG_PREFIX: &str = "sweeproute-node";

/// Configuration for the rolling file appender: the directory log
/// files live in, and the file-name prefix inside that directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRotationConfig {
    directory: PathBuf,
    prefix: String,
}

impl LogRotationConfig {
    /// Build a validated config. The prefix must be a plain file-name
    /// component: empty prefixes and prefixes containing a path
    /// separator or a parent reference are refused here, before any
    /// file is touched, so a bad prefix can never redirect log files
    /// outside the configured directory.
    pub fn new(
        directory: impl Into<PathBuf>,
        prefix: impl Into<String>,
    ) -> Result<Self, LogRotationError> {
        let directory = directory.into();
        let prefix = prefix.into();
        if directory.as_os_str().is_empty() {
            return Err(LogRotationError::EmptyDirectory);
        }
        if prefix.is_empty() || prefix.contains('/') || prefix.contains('\\') || prefix == ".." {
            return Err(LogRotationError::InvalidPrefix(prefix));
        }
        Ok(Self { directory, prefix })
    }

    /// Config with the default prefix in the given directory.
    pub fn with_default_prefix(directory: impl Into<PathBuf>) -> Result<Self, LogRotationError> {
        Self::new(directory, DEFAULT_LOG_PREFIX)
    }

    /// Directory the rotated log files are written to.
    #[must_use]
    pub fn directory(&self) -> &std::path::Path {
        &self.directory
    }

    /// File-name prefix for the rotated log files.
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }
}

/// Why a rolling log writer could not be built. Every variant is a
/// startup failure: the caller fails closed instead of running with
/// file logging silently absent.
#[derive(Debug)]
pub enum LogRotationError {
    /// The configured log directory path was empty.
    EmptyDirectory,
    /// The configured file-name prefix was not a plain file name.
    InvalidPrefix(String),
    /// The library refused to build the appender in the configured
    /// directory (unwritable, or the path is not a directory).
    AppenderBuild(String),
}

impl fmt::Display for LogRotationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyDirectory => f.write_str("log directory must not be empty"),
            Self::InvalidPrefix(prefix) => {
                write!(f, "log file prefix is not a plain file name: {prefix:?}")
            }
            Self::AppenderBuild(err) => {
                write!(f, "rolling log appender refused the directory: {err}")
            }
        }
    }
}

impl std::error::Error for LogRotationError {}

/// Guard for the non-blocking log writer. It wraps the library's
/// worker guard and must be held for the whole process lifetime:
/// dropping it flushes and stops the background writer thread.
/// It is deliberately not `Clone` and owns no other resource.
pub struct LogRotationGuard {
    _worker: WorkerGuard,
}

impl fmt::Debug for LogRotationGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogRotationGuard").finish_non_exhaustive()
    }
}

/// Build the daily rolling, non-blocking log writer for `config`.
///
/// Returns the writer to hand to `tracing-subscriber` (or any
/// `std::io::Write` consumer) together with the guard the caller
/// must hold until shutdown. Construction fails closed: if the
/// library cannot create its log file in the configured directory,
/// this returns [`LogRotationError::AppenderBuild`] and no writer
/// is produced.
pub fn build_log_writer(
    config: &LogRotationConfig,
) -> Result<(NonBlocking, LogRotationGuard), LogRotationError> {
    let appender: RollingFileAppender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(config.prefix())
        .filename_suffix("log")
        .build(config.directory())
        .map_err(|err| LogRotationError::AppenderBuild(err.to_string()))?;
    let (writer, worker) = tracing_appender::non_blocking(appender);
    Ok((writer, LogRotationGuard { _worker: worker }))
}

#[cfg(test)]
mod tests;
