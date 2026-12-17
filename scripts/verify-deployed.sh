#!/usr/bin/env bash
# Is what runs at the addresses in the README built from this repository?
#
# Takes the commit and the contract ids from the README's "On testnet"
# section, packs that commit, rebuilds both contracts from it in the pinned
# image on this machine, and compares with what the ledger holds. Reads from
# the network; sends nothing and needs no account.
#
# Needs: cargo, stellar (CLI 30.0.1), docker, git with this repository's
# history. Takes one to three minutes.
set -euo pipefail
cd "$(dirname "$0")/.."

fail() { printf '\n   FAILED: %s\n' "$*" >&2; exit 1; }
for tool in cargo stellar docker git; do
  command -v "$tool" >/dev/null || fail "this script needs '$tool' on the PATH"
done

# The one README line or table row that starts with the given text.
row() { grep -m1 "^$1" README.md || fail "the README has no line starting with: $1"; }
COMMIT="$(row 'From a run of `./scripts/demo.sh` at commit' | grep -oE '`[0-9a-f]{7,40}`' | tr -d '`')"
REGISTRY="$(row '| Registry |' | grep -oE 'C[A-Z2-7]{55}')"
VAULT="$(row '| Vault' | grep -oE 'C[A-Z2-7]{55}')"
git cat-file -e "$COMMIT^{commit}" 2>/dev/null || fail "commit $COMMIT is not in this clone (a shallow clone? try: git fetch --unshallow)"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/countersign-deployed.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
cargo install --quiet --locked --path cli --root "$WORK/tool" 2>"$WORK/tool.log" \
  || { tail -30 "$WORK/tool.log" >&2; fail "could not build the tool"; }
git archive --format=tar.gz --prefix=countersign-src/ "$COMMIT" >"$WORK/source.tar.gz"

echo "commit $COMMIT, on $(uname -srm), as uid $(id -u)"
for contract in "$REGISTRY" "$VAULT"; do
  echo "contract $contract"
  "$WORK/tool/bin/stellar-countersign" verify --network testnet --contract "$contract" --source "$WORK/source.tar.gz" \
    >"$WORK/report.json" 2>"$WORK/report.log" \
    || { grep -E '^(MISMATCH|error)' "$WORK/report.log" || tail -30 "$WORK/report.log"; fail "this does not show that $contract was built from $COMMIT"; } >&2
  grep -E '^(wasm |recipe |REPRODUCED)' "$WORK/report.log" | sed 's/^/   /'
done
