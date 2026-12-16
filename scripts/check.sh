#!/usr/bin/env sh
# Everything that has to hold before a change is committed: formatting, lints
# with warnings as errors, and every test. Stops at the first failure.
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --package countersign-vault --all-targets --features v2 --locked -- -D warnings
cargo test --workspace --locked
cargo test --package countersign-vault --features v2 --locked
echo "check: all green"
