//! EVM Chain Integration Module
//!
//! This module provides integration with EVM-compatible chains using the Alloy library.
//! It includes support for Ethereum, Polygon, and BNB chains with feature flags.

pub mod chain_registry;
pub mod payment_processor;
pub mod token_registry;

#[cfg(feature = "ethereum")]
pub mod ethereum;

#[cfg(feature = "polygon")]
pub mod polygon;

#[cfg(feature = "bnb")]
pub mod bnb;
