# Contributing to EVM Chain Integration

Thank you for your interest in contributing to the EVM chain integration module!

## Overview

This module provides integration with EVM-compatible chains (Ethereum, Polygon, BNB) using the Alloy library. It includes chain and token validation, payment processing, and proper error handling.

## Architecture

The module is organized into several components:

1. **Chain Registry** - Manages supported chains and their validation
2. **Token Registry** - Manages supported tokens and their validation
3. **Payment Processor** - Handles payment operations with validation
4. **Chain-Specific Modules** - Ethereum, Polygon, and BNB implementations

## Feature Flags

The module uses feature flags to enable/disable specific chains:

- `ethereum` - Enables Ethereum chain integration
- `polygon` - Enables Polygon chain integration
- `bnb` - Enables BNB chain integration

## Development Setup

1. Ensure you have Rust 1.101.0 installed
2. Run `cargo check` to verify compilation
3. Run `cargo test` to run tests

## Testing

Tests are located in each module file and can be run with `cargo test`.

## Code Style

Follow the existing code style and conventions. Use `cargo fmt` to format code.

## Dependencies

Dependencies are managed through Cargo.toml. Only add dependencies that are necessary for the core functionality.

## Security Considerations

- Always validate chain IDs to prevent transactions on wrong chains
- Always validate token decimals to prevent precision errors
- Ensure unused chains/routes are completely absent when features are disabled
- Never commit secrets or sensitive information

## Reporting Issues

Please report any issues or bugs in the GitHub repository issues section.