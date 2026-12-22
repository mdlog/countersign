#!/usr/bin/env bash
# Measure what the contracts cost at their worst, by simulation on testnet,
# against the limits the network reports for itself.
#
# Worst case: the most verifiers a policy can name (16), every one of them
# with a statement on record.
#
# This deploys a registry and a vault of its own, used for nothing else, and
# fills the registry with statements from sixteen throwaway accounts that
# never rebuilt anything. Those statements are there to be counted, not
# believed: do not point at this instance as evidence that anything was
# verified. The wasm files are built on this machine, without the container,
# because only their cost matters here.
#
# Needs: cargo, stellar (CLI 30.x), python3. Takes two to three minutes.
set -euo pipefail
cd "$(dirname "$0")/.."
export STELLAR_NETWORK="${STELLAR_NETWORK:-testnet}"

fail() { printf '\n   FAILED: %s\n' "$*" >&2; exit 1; }
for tool in cargo stellar python3; do
  command -v "$tool" >/dev/null || fail "this script needs '$tool' on the PATH"
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/countersign-measure.XXXXXX")"
export XDG_CONFIG_HOME="$WORK/config"
LOG="$WORK/log"
echo "working directory: $WORK"
send() {
  for _ in 1 2 3; do
    if "$@" 2>>"$LOG"; then return 0; fi
    sleep 5
  done
  tail -20 "$LOG" >&2; fail "could not send: $*"
}

echo "building the contracts on this machine..."
stellar contract build --locked --package countersign-registry --out-dir "$WORK/wasm" >>"$LOG" 2>&1
stellar contract build --locked --package countersign-vault --out-dir "$WORK/wasm" >>"$LOG" 2>&1
stellar contract build --locked --package countersign-vault --features v2 --out-dir "$WORK/wasm-v2" >>"$LOG" 2>&1

echo "creating an admin and sixteen accounts to stand in for verifiers..."
stellar keys generate admin --fund >>"$LOG" 2>&1 || fail "could not fund the admin"
ADMIN="$(stellar keys public-key admin)"
VERIFIERS=()
fund() { stellar keys generate "$1" --fund >>"$LOG" 2>&1 || fail "could not fund $1"; }
all() { local job; for job in "$@"; do wait "$job" || exit 1; done; }
JOBS=()
for i in $(seq 1 16); do fund "v$i" & JOBS+=($!); done
all "${JOBS[@]}"
for i in $(seq 1 16); do VERIFIERS+=("$(stellar keys public-key "v$i")"); done
list() { local n="$1" out="" i; for i in $(seq 0 $((n - 1))); do out="$out\"${VERIFIERS[$i]}\","; done; echo "[${out%,}]"; }

REGISTRY="$(send stellar contract deploy --wasm "$WORK/wasm/countersign_registry.wasm" --source-account admin)"
XLM="$(stellar contract id asset --asset native)"
POLICY="{\"notice\":604800,\"registry\":\"$REGISTRY\",\"threshold\":16,\"verifiers\":$(list 16)}"
VAULT="$(send stellar contract deploy --wasm "$WORK/wasm/countersign_vault.wasm" --source-account admin -- --admin "$ADMIN" --token "$XLM" --policy "$POLICY")"
V2="$(send stellar contract upload --wasm "$WORK/wasm-v2/countersign_vault.wasm" --source-account admin)"
echo "registry $REGISTRY"
echo "vault    $VAULT"

# The largest recipe the registry stores: every list full, every value at its limit.
RECIPE="$(python3 - <<'PY'
import json
image = "docker.io/stellar/stellar-cli:30.0.1@sha256:" + "88" * 32
pad = lambda prefix, n: prefix + "a" * (n - len(prefix))
print(json.dumps({
    "bldarg": [pad("arg%02d" % i, 256) for i in range(16)],
    "bldimg": pad(image.split("@")[0], 256 - 72) + "@sha256:" + "88" * 32,
    "bldopt": sorted(pad("--opt%02d=" % i, 256) for i in range(32)),
    "source_sha256": "11" * 32,
    "source_uri": pad("https://example.com/", 512),
}))
PY
)"
SMALL='{"bldarg":[],"bldimg":"docker.io/stellar/stellar-cli:30.0.1@sha256:'"$(printf '88%.0s' $(seq 32))"'","bldopt":["--locked"],"source_sha256":"'"$(printf '22%.0s' $(seq 32))"'","source_uri":null}'

# measure <label> <signer> <contract> <function and arguments...>: simulate, print one table row.
measure() {
  local label="$1" signer="$2" contract="$3"; shift 3
  stellar contract invoke --id "$contract" --source-account "$signer" --build-only -- "$@" 2>>"$LOG" \
    | stellar tx simulate --source-account "$signer" 2>>"$LOG" | stellar tx decode 2>>"$LOG" \
    | LABEL="$label" LIMITS="$WORK/limits.json" python3 -c '
import json, os, sys
tx = json.load(sys.stdin)["tx"]["tx"]
soroban = tx["ext"]["v1"]
res = soroban["resources"]
lim = json.load(open(os.environ["LIMITS"]))
entries = len(res["footprint"]["read_only"]) + len(res["footprint"]["read_write"])
pct = lambda used, of: "%.1f%%" % (100.0 * used / of)
print("| %s | %s (%s) | %d (%s) | %s (%s) | %s (%s) | %.4f |" % (
    os.environ["LABEL"],
    format(int(res["instructions"]), ","), pct(int(res["instructions"]), lim["instructions"]),
    entries, pct(entries, lim["footprint"]),
    format(int(res["disk_read_bytes"]), ","), pct(int(res["disk_read_bytes"]), lim["read_bytes"]),
    format(int(res["write_bytes"]), ","), pct(int(res["write_bytes"]), lim["write_bytes"]),
    int(soroban["resource_fee"]) / 1e7))'
}

stellar network settings --output json 2>>"$LOG" | python3 -c '
import json, sys
found = {}
def walk(node):
    if isinstance(node, dict):
        for key, value in node.items():
            if isinstance(value, (dict, list)): walk(value)
            else: found[key] = value
    elif isinstance(node, list):
        for item in node: walk(item)
walk(json.load(sys.stdin))
json.dump({"instructions": int(found["tx_max_instructions"]), "footprint": int(found["tx_max_footprint_entries"]),
           "read_bytes": int(found["tx_max_disk_read_bytes"]), "write_bytes": int(found["tx_max_write_bytes"])}, sys.stdout)' >"$WORK/limits.json"
echo "limits per transaction, as $STELLAR_NETWORK reports them: $(cat "$WORK/limits.json")"

WASM="$V2"
echo
echo "| call | instructions | ledger entries | bytes read | bytes written | resource fee (XLM) |"
echo "|---|---|---|---|---|---|"
measure "propose, the largest recipe the registry stores" admin "$REGISTRY" propose --recipe "$RECIPE"
measure "propose, a typical recipe" admin "$REGISTRY" propose --recipe "$SMALL"
RID="$(send stellar contract invoke --id "$REGISTRY" --source-account admin --send=yes -- propose --recipe "$SMALL" | tr -d '"')"
measure "attest, a verifier's first statement about a wasm" v1 "$REGISTRY" attest --verifier "${VERIFIERS[0]}" --wasm_hash "$WASM" --recipe_id "$RID" --outcome '"Reproduced"'
measure "request, asking verifiers for a rebuild" admin "$REGISTRY" request --author "$ADMIN" --wasm_hash "$WASM" --recipe_id "$RID"
says() { send stellar contract invoke --id "$REGISTRY" --source-account "v$1" --send=yes -- \
    attest --verifier "${VERIFIERS[$(($1 - 1))]}" --wasm_hash "$WASM" --recipe_id "$RID" --outcome '"Reproduced"' >/dev/null; }
JOBS=()
for i in $(seq 1 16); do says "$i" & JOBS+=($!); done
all "${JOBS[@]}"
measure "attest, replacing a statement" v1 "$REGISTRY" attest --verifier "${VERIFIERS[0]}" --wasm_hash "$WASM" --recipe_id "$RID" --outcome '"Reproduced"'
measure "tally, 1 verifier named" admin "$REGISTRY" tally --wasm_hash "$WASM" --verifiers "$(list 1)"
measure "tally, 16 verifiers named, all with statements" admin "$REGISTRY" tally --wasm_hash "$WASM" --verifiers "$(list 16)"
measure "tally_contract, 16 verifiers named" admin "$REGISTRY" tally_contract --contract "$VAULT" --verifiers "$(list 16)"
measure "announce another policy of 16 verifiers" admin "$VAULT" announce_policy --policy "$POLICY"
measure "vault upgrade through the guard, policy of 16 of 16" admin "$VAULT" upgrade --new_wasm_hash "$V2"
echo
echo "Measured on $(date -u +%Y-%m-%d) by simulation on $STELLAR_NETWORK. Percentages are of the network's per-transaction limit."
