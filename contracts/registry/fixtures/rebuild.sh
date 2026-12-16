#!/usr/bin/env sh
# Rebuild the test fixtures probe_v1.wasm and probe_v2.wasm from probe/.
set -eu
cd "$(dirname "$0")/probe"
stellar contract build
cp target/wasm32v1-none/release/probe.wasm ../probe_v1.wasm
stellar contract build --features v2
cp target/wasm32v1-none/release/probe.wasm ../probe_v2.wasm
sha256sum ../probe_v1.wasm ../probe_v2.wasm
