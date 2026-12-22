#!/usr/bin/env sh
# Everything that has to hold before a change to the Rust code is committed:
# formatting, lints with warnings as errors, and every test that needs neither
# Docker nor a network. Stops at the first failure. The page in web/ has its
# own: npm test && npm run build.
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --package countersign-vault --all-targets --features v2 --locked -- -D warnings
cargo test --workspace --locked
cargo test --package countersign-vault --features v2 --locked
cd examples/openzeppelin
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
echo "check: all green"
