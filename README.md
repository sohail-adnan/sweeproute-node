# Sweeproute Node

A payment processing node for the Sweeproute network.

## Building

```bash
cargo build
```

## Testing

```bash
cargo test
```

### Environment Variable Tests

Some tests manipulate environment variables using functions that are marked as unsafe in newer versions of Rust. These tests are conditionally compiled with the `allow-env-tests` feature flag.

To run these tests, you need to temporarily disable the `forbid(unsafe_code)` lint by commenting out the following line in `Cargo.toml`:

```toml
# unsafe_code = "forbid"  # Comment this out to run env tests
```

Then run:

```bash
cargo test --features allow-env-tests
```

Note: Remember to re-enable the lint after running the tests for security reasons.