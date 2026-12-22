#!/usr/bin/env bash
# Is what runs at the addresses in deployment.json built from this repository?
#
# Packs the commit named there, rebuilds both contracts from it in the pinned
# image on this machine, side by side, and compares with what the ledger
# holds. Reads from the network; sends nothing and needs no account.
#
# Needs: cargo, stellar (CLI 30.0.1), docker, git with this repository's
# history. Takes about a minute.
set -euo pipefail
cd "$(dirname "$0")/.."

fail() { printf '\n   FAILED: %s\n' "$*" >&2; exit 1; }
for tool in cargo stellar docker git; do
  command -v "$tool" >/dev/null || fail "this script needs '$tool' on the PATH"
done

known() { grep -o "\"$1\": *\"[^\"]*\"" deployment.json | cut -d'"' -f4; }
COMMIT="$(known commit)"
REGISTRY="$(known registry)"
VAULT="$(known vault)"
git cat-file -e "$COMMIT^{commit}" 2>/dev/null || fail "commit $COMMIT is not in this clone (a shallow clone? try: git fetch --unshallow)"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/countersign-deployed.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
cargo install --quiet --locked --path cli --root "$WORK/tool" 2>"$WORK/tool.log" \
  || { tail -30 "$WORK/tool.log" >&2; fail "could not build the tool"; }
git archive --format=tar.gz --prefix=countersign-src/ "$COMMIT" >"$WORK/source.tar.gz"

echo "commit $COMMIT, on $(uname -srm), as uid $(id -u)"
rebuild() { # rebuild <name> <contract>
  "$WORK/tool/bin/stellar-countersign" verify --network testnet --contract "$2" --source "$WORK/source.tar.gz" \
    >"$WORK/$1.json" 2>"$WORK/$1.log" \
    || { { grep -E '^(MISMATCH|error)' "$WORK/$1.log" || tail -30 "$WORK/$1.log"; } >&2; return 1; }
}
docker pull --quiet "$(grep -m1 '^IMAGE=' scripts/demo.sh | cut -d'"' -f2)" >/dev/null
rebuild registry "$REGISTRY" & FIRST=$!
rebuild vault "$VAULT" & SECOND=$!
wait "$FIRST" || fail "this does not show that $REGISTRY was built from $COMMIT"
wait "$SECOND" || fail "this does not show that $VAULT was built from $COMMIT"
for name in registry vault; do
  echo "$name"
  grep -E '^(wasm |recipe |REPRODUCED)' "$WORK/$name.log" | sed 's/^/   /'
done
