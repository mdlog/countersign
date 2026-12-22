#!/usr/bin/env bash
# The claims about the deployed contracts, asked of the testnet in half a
# minute. Reads only: nothing is sent, no account or Docker is needed. The
# upgrades are simulated, which means the network runs the vault's own code as
# if its admin had asked and says what would have happened.
#
# Needs: stellar (CLI 30.x).
set -euo pipefail
cd "$(dirname "$0")/.."

fail() { printf '   FAILED: %s\n' "$*" >&2; exit 1; }
ok()   { printf '   ok: %s\n' "$*"; }
command -v stellar >/dev/null || fail "this script needs 'stellar' on the PATH"
known() { grep -o "\"$1\": *\"[^\"]*\"" deployment.json | cut -d'"' -f4; }

export STELLAR_NETWORK; STELLAR_NETWORK="$(known network)"
REGISTRY="$(known registry)"
VAULT="$(known vault)"
ADMIN="$(known admin)"
ask() { stellar contract invoke --id "$1" --source-account "$ADMIN" --send=no -- "${@:2}" 2>&1; }
expect() { # expect <what it shows> <text> <answer>
  grep -qF -- "$2" <<<"$3" || { echo "$3" >&2; fail "expected $2 in the answer above"; }
  ok "$1"
}

two_or_more() { # two_or_more <what it shows> <which count> <answer>
  # The policy asks for two. Another verifier may have joined them since.
  grep -qE "\"$2\":([2-9]|1[0-6])[,}]" <<<"$3" || { echo "$3" >&2; fail "expected two or more $2 in the answer above"; }
  ok "$1"
}

echo "registry $REGISTRY"
echo "vault    $VAULT"
POLICY="$(ask "$VAULT" policy)"
VERIFIERS="$(grep -o '"verifiers":\[[^]]*\]' <<<"$POLICY" | cut -d: -f2-)"
RUNNING="$(ask "$REGISTRY" tally_contract --contract "$VAULT" --verifiers "$VERIFIERS")"
expect "the vault runs version 2 of its code" "$(known v2)" "$RUNNING"
expect "no verifier objects to that code" '"objections":0' "$RUNNING"
two_or_more "at least two verifiers reproduced it" confirmations "$RUNNING"
IMPOSTOR="$(known impostor)"
two_or_more "at least two object to the altered code" objections "$(ask "$REGISTRY" tally --wasm_hash "$IMPOSTOR" --verifiers "$VERIFIERS")"
expect "the vault refuses its own admin the altered code" '#5806' "$(ask "$VAULT" upgrade --new_wasm_hash "$IMPOSTOR" || true)"
expect "the vault refuses code nobody has looked at" '#5806' "$(ask "$VAULT" upgrade --new_wasm_hash "$(printf '07%.0s' $(seq 32))" || true)"
if REPLY="$(ask "$VAULT" upgrade --new_wasm_hash "$(known v1)")"; then
  ok "the vault would accept version 1, which they did reproduce"
else
  echo "$REPLY" >&2; fail "the vault should accept version 1"
fi
