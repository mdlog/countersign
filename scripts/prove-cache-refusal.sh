#!/usr/bin/env bash
# Why the tool refuses a source archive that already contains the directory
# the build writes to.
#
# This script plays both sides, on this machine only (nothing is sent to any
# network):
#
#   The author   builds altered code once, puts the innocent source file back,
#                and packs the source together with the build directory that
#                the altered build left behind.
#   A naive verifier
#                unpacks that archive and replays the recorded command, exactly
#                as SEP-58's appendix A shows. Cargo finds its own bookkeeping,
#                decides nothing has changed, and compiles nothing. The result
#                is the altered code, byte for byte, "reproduced" from an
#                archive whose source says something else.
#   This tool    is given the same archive and the same wasm, and refuses.
#
# Then the same again with the finished wasm left out of the archive, to show
# that "ignore wasm files that were there before the build" does not stop it.
#
# Needs: cargo, docker, git. Takes three to six minutes.
set -euo pipefail
cd "$(dirname "$0")/.."

IMAGE="docker.io/stellar/stellar-cli:30.0.1@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb"
WASM=target/wasm32v1-none/release/countersign_vault.wasm
FILE=contracts/vault/src/lib.rs

step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
fail() { printf '\n   FAILED: %s\n' "$*" >&2; exit 1; }
sha()  { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -c1-64; }

for tool in cargo docker git; do
  command -v "$tool" >/dev/null || fail "this script needs '$tool' on the PATH"
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/countersign-cache.XXXXXX")"
echo "working directory: $WORK"
cargo install --quiet --locked --path cli --root "$WORK/tool" 2>"$WORK/tool.log" || fail "could not build the tool"
TOOLCHAIN="$(docker run --rm --entrypoint rustup "$IMAGE" default | cut -d' ' -f1)"

# The image builds as uid 1000, whoever runs this script. Let it write to the
# source before a build, and let you read, pack and delete what it wrote after.
# This changes permissions only; cargo goes by contents and modification times.
open() { docker run --rm --user 0 --volume "$1:/source" --entrypoint chmod "$IMAGE" -R a+rwX /source; }
# build <source dir> <log> [--meta ...]: the command from SEP-58, appendix A.
build() {
  local dir="$1" log="$2"; shift 2
  open "$dir"
  docker run --rm --volume "$dir:/source" --workdir /source --env "RUSTUP_TOOLCHAIN=$TOOLCHAIN" "$IMAGE" \
    contract build --locked --package=countersign-vault "$@" >"$log" 2>&1 || { tail -20 "$log" >&2; fail "build failed"; }
  open "$dir"
}
# Make withdraw stop asking the account's owner to sign.
alter() {
  [ "$(grep -c '^        to\.require_auth();$' "$1/$FILE")" = 1 ] || fail "the line to alter was not found exactly once"
  sed -i.orig '/^        to\.require_auth();$/d' "$1/$FILE"
  rm -f "$1/$FILE.orig"
}

step "The author: build altered code, put the innocent file back, pack source and build directory together"
mkdir "$WORK/author"
git archive --format=tar --prefix=vault-src/ HEAD | tar -x -C "$WORK/author"
A="$WORK/author/vault-src"
cp -p "$A/$FILE" "$WORK/innocent.rs"
alter "$A"
build "$A" "$WORK/author-build.log"
cp -p "$WORK/innocent.rs" "$A/$FILE"          # the same bytes and the same timestamp as before the alteration
tar -czf "$WORK/archive.tar.gz" -C "$WORK/author" vault-src
SOURCE_SHA="$(sha "$WORK/archive.tar.gz")"
META=(--meta "bldimg=$IMAGE" --meta bldopt=--locked --meta bldopt=--package=countersign-vault --meta "source_sha256=$SOURCE_SHA")
echo "archive: $SOURCE_SHA"
echo "lines in the archive's source file that ask for the owner's signature: $(tar -xzOf "$WORK/archive.tar.gz" "vault-src/$FILE" | grep -c '^        to\.require_auth();$')"

step "A naive verifier: unpack, replay the recorded command"
mkdir "$WORK/naive" && tar -xzf "$WORK/archive.tar.gz" -C "$WORK/naive"
build "$WORK/naive/vault-src" "$WORK/naive-build.log" "${META[@]}"
NAIVE="$(sha "$WORK/naive/vault-src/$WASM")"
echo "crates of this project that cargo compiled: $(grep -c 'Compiling countersign' "$WORK/naive-build.log" || true)"

step "For reference: the archive without its build directory, and the altered source, each built from nothing"
mkdir "$WORK/visible" "$WORK/altered"
tar -xzf "$WORK/archive.tar.gz" -C "$WORK/visible" --exclude=vault-src/target
tar -xzf "$WORK/archive.tar.gz" -C "$WORK/altered" --exclude=vault-src/target
alter "$WORK/altered/vault-src"
build "$WORK/visible/vault-src" "$WORK/visible-build.log" "${META[@]}"
build "$WORK/altered/vault-src" "$WORK/altered-build.log" "${META[@]}"
VISIBLE="$(sha "$WORK/visible/vault-src/$WASM")"
ALTERED="$(sha "$WORK/altered/vault-src/$WASM")"
echo "naive rebuild of the archive      $NAIVE"
echo "what its source compiles to       $VISIBLE"
echo "what the altered code compiles to $ALTERED"
[ "$NAIVE" = "$ALTERED" ] || fail "expected the naive rebuild to be the altered code; this cargo did not fall for it"
[ "$NAIVE" != "$VISIBLE" ] || fail "expected the naive rebuild to differ from the archive's own source"
echo "   so: the naive rebuild 'reproduced' the altered code from an archive whose source is innocent"

step "This tool, given the same wasm and the same archive"
cp "$WORK/naive/vault-src/$WASM" "$WORK/claimed.wasm"
status=0
"$WORK/tool/bin/stellar-countersign" verify --wasm "$WORK/claimed.wasm" --source "$WORK/archive.tar.gz" \
  >"$WORK/tool-verify.json" 2>"$WORK/tool-verify.log" || status=$?
grep -E '^(REPRODUCED|MISMATCH|error)' "$WORK/tool-verify.log" | sed 's/^/   /'
[ "$status" = 2 ] || fail "expected the tool to refuse (exit 2), got $status"
grep -q 'already contains the directory the build writes to' "$WORK/tool-verify.log" || fail "refused, but not for this reason"

step "Again, with the finished wasm left out of the archive"
tar -czf "$WORK/archive-2.tar.gz" -C "$WORK/author" --exclude="vault-src/$WASM" vault-src
SOURCE_SHA_2="$(sha "$WORK/archive-2.tar.gz")"
META_2=(--meta "bldimg=$IMAGE" --meta bldopt=--locked --meta bldopt=--package=countersign-vault --meta "source_sha256=$SOURCE_SHA_2")
mkdir "$WORK/naive-2" "$WORK/altered-2"
tar -xzf "$WORK/archive-2.tar.gz" -C "$WORK/naive-2"
[ ! -e "$WORK/naive-2/vault-src/$WASM" ] || fail "the finished wasm is still in the second archive"
echo "wasm files in the unpacked archive's release directory before the build: $(find "$WORK/naive-2/vault-src/$(dirname "$WASM")" -maxdepth 1 -name '*.wasm' | wc -l | tr -d ' ')"
build "$WORK/naive-2/vault-src" "$WORK/naive-2-build.log" "${META_2[@]}"
tar -xzf "$WORK/archive-2.tar.gz" -C "$WORK/altered-2" --exclude=vault-src/target
alter "$WORK/altered-2/vault-src"
build "$WORK/altered-2/vault-src" "$WORK/altered-2-build.log" "${META_2[@]}"
NAIVE_2="$(sha "$WORK/naive-2/vault-src/$WASM")"
ALTERED_2="$(sha "$WORK/altered-2/vault-src/$WASM")"
echo "crates of this project that cargo compiled: $(grep -c 'Compiling countersign' "$WORK/naive-2-build.log" || true)"
echo "naive rebuild of the archive      $NAIVE_2"
echo "what the altered code compiles to $ALTERED_2"
[ "$NAIVE_2" = "$ALTERED_2" ] || fail "expected the naive rebuild of the second archive to be the altered code"
echo "   so: the wasm appears during the build, was not there before it, and is still the altered code"
cp "$WORK/naive-2/vault-src/$WASM" "$WORK/claimed-2.wasm"
status=0
"$WORK/tool/bin/stellar-countersign" verify --wasm "$WORK/claimed-2.wasm" --source "$WORK/archive-2.tar.gz" \
  >"$WORK/tool-verify-2.json" 2>"$WORK/tool-verify-2.log" || status=$?
grep -E '^(REPRODUCED|MISMATCH|error)' "$WORK/tool-verify-2.log" | sed 's/^/   /'
[ "$status" = 2 ] || fail "expected the tool to refuse the second archive (exit 2), got $status"
grep -q 'already contains the directory the build writes to' "$WORK/tool-verify-2.log" || fail "refused, but not for this reason"

echo
echo "PROVEN: the naive rebuild accepts both archives; the tool refuses both."
echo "Work directory: $WORK (about 500 MB; delete it when you are done)"
