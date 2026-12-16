#!/usr/bin/env sh
# Rebuild the wasm test fixtures from probe/.
#
#   probe_v1.wasm    the probe contract
#   probe_v2.wasm    the same source built with --features v2
#   probe_meta.wasm  v2 again, with SEP-58 fields and one unrelated entry
#                    recorded in its metadata
#
# These are built with whatever toolchain is installed, so their hashes change
# from machine to machine. Nothing depends on the hashes.
set -eu
cd "$(dirname "$0")/probe"
unset CARGO_TARGET_DIR
out=target/wasm32v1-none/release/probe.wasm
stellar contract build
cp "$out" ../probe_v1.wasm
stellar contract build --features v2
cp "$out" ../probe_v2.wasm
stellar contract build --features v2 \
  --meta bldimg=docker.io/stellar/stellar-cli:30.0.1@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb \
  --meta bldopt=--locked \
  --meta bldopt=--features=v2 \
  --meta note=hello \
  --meta source_uri=https://example.com/probe-0.0.0.tar.gz \
  --meta source_sha256=0202020202020202020202020202020202020202020202020202020202020202
cp "$out" ../probe_meta.wasm
rm -rf target
sha256sum ../probe_v1.wasm ../probe_v2.wasm ../probe_meta.wasm
