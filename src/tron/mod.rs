//! Tron blockchain adapter for USDT/TRX support.
//!
//! Implements TRC20 token watching, address validation, and integration
//! with the existing watcher infrastructure.

pub mod address;
pub mod watcher;

pub use address::{TronAddress, validate_tron_address};
pub use watcher::{TronTransferLog, parse_trc20_transfer_log};
