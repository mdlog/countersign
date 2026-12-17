#!/usr/bin/env bash
# The whole thing, end to end, on Stellar testnet, with throwaway accounts.
#
#   1. Build the registry and the example vault from a source archive, inside
#      the pinned Stellar CLI image, so each wasm records its own recipe.
#   2. Deploy both. The vault's policy: two named verifiers, both must agree.
#   3. Both verifiers rebuild what is deployed and record the result.
#   4. Try to upgrade the vault to a wasm that claims the same source but was
#      built from altered code. The vault refuses; the verifiers' rebuilds
#      object, on-chain.
#   5. Upgrade the vault to the honest next version. Refused until both
#      verifiers have reproduced it, then accepted, deposits intact.
#   6. Pay to keep both contracts on the ledger for about 180 days.
#
# Needs: cargo, stellar (CLI 30.x), docker, git, curl. Takes nine to thirteen
# minutes, most of it compiling inside the container. Keys are generated into a
# temporary directory of their own; your Stellar identities are not touched.
#
# Both verifiers run on this one machine here. That shows the mechanism, not
# independence: independent verifiers are different people's machines.
set -euo pipefail
cd "$(dirname "$0")/.."

IMAGE="docker.io/stellar/stellar-cli:30.0.1@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb"
export STELLAR_NETWORK="${STELLAR_NETWORK:-testnet}"

step() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
ok()   { printf '   ok: %s\n' "$*"; }
fail() { printf '\n   FAILED: %s\n' "$*" >&2; exit 1; }
sha()  { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -c1-64; }

for tool in cargo stellar docker git curl; do
  command -v "$tool" >/dev/null || fail "this script needs '$tool' on the PATH"
done
docker info >/dev/null 2>&1 || fail "docker is installed but not running"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/countersign-demo.XXXXXX")"
export XDG_CONFIG_HOME="$WORK/config"      # the Stellar CLI keeps its keys under here
LOG="$WORK/transactions.log"
echo "working directory: $WORK"

# Send a transaction; the network sometimes drops one, so try three times.
send() {
  for _ in 1 2 3; do
    if "$@" 2>>"$LOG"; then return 0; fi
    sleep 5
  done
  tail -20 "$LOG" >&2
  fail "could not send: $*"
}

# A call that the contract must refuse with the given error number.
refused() {
  local code="$1" out; shift
  if out="$("$@" 2>&1)"; then
    echo "$out"; fail "expected the contract to refuse with #$code, but the call went through"
  fi
  grep -q "#$code" <<<"$out" || { echo "$out"; fail "expected error #$code"; }
  ok "refused with error #$code"
}

# A verification that must end the given way: 0 reproduced, 1 mismatch.
# The container's build log goes to a file; the tool's own lines are shown.
RUNS=0
verify_expecting() {
  local want="$1" got=0; shift
  RUNS=$((RUNS + 1))
  local out="$WORK/verify-$RUNS"
  stellar countersign verify "$@" >"$out.json" 2>"$out.log" || got=$?
  grep -E '^(wasm |recipe |REPRODUCED|MISMATCH|recorded|error)' "$out.log" | sed 's/^/   /'
  [ "$got" -eq "$want" ] || { tail -30 "$out.log" >&2; fail "verify ended with $got, expected $want (see $out.log)"; }
}

step "0. Build the tool and put it on the PATH as a Stellar CLI plugin"
cargo install --quiet --locked --path cli --root "$WORK/tool" 2>"$WORK/tool.log" \
  || { tail -30 "$WORK/tool.log" >&2; fail "could not build the tool"; }
export PATH="$WORK/tool/bin:$PATH"
stellar countersign --version

step "1. Pack the source and build the contracts from the archive, in the pinned image"
git archive --format=tar.gz --prefix=countersign-src/ HEAD >"$WORK/source.tar.gz"
SOURCE="$WORK/source.tar.gz"
echo "source archive sha256: $(sha "$SOURCE")"
build() { # build <out-dir> <options...>
  local out="$1"; shift
  stellar countersign build --source "$SOURCE" --image "$IMAGE" "$@" --out-dir "$out" >"$out.json" 2>"$out.log" \
    || { tail -30 "$out.log" >&2; fail "build failed, see $out.log"; }
}
build "$WORK/registry" --opt=--locked --opt=--package=countersign-registry
build "$WORK/v1"       --opt=--locked --opt=--package=countersign-vault
build "$WORK/v2"       --opt=--locked --opt=--package=countersign-vault --opt=--features=v2
REGISTRY_WASM="$WORK/registry/countersign_registry.wasm"
V1_WASM="$WORK/v1/countersign_vault.wasm"
V2_WASM="$WORK/v2/countersign_vault.wasm"
echo "registry  $(sha "$REGISTRY_WASM")"
echo "vault v1  $(sha "$V1_WASM")"
echo "vault v2  $(sha "$V2_WASM")"

step "1b. Build the impostor: same recorded recipe as v2, but the source was altered first"
# The alteration: withdraw no longer asks the account's owner to sign.
mkdir "$WORK/altered" && tar -xzf "$SOURCE" -C "$WORK/altered"
ALTERED="$WORK/altered/countersign-src"
[ "$(grep -c '^        to\.require_auth();$' "$ALTERED/contracts/vault/src/lib.rs")" = 1 ] \
  || fail "the line to alter was not found exactly once"
sed -i.orig '/^        to\.require_auth();$/d' "$ALTERED/contracts/vault/src/lib.rs"
TOOLCHAIN="$(docker run --rm --entrypoint rustup "$IMAGE" default | cut -d' ' -f1)"
chmod -R a+rwX "$ALTERED"     # the image builds as uid 1000, whoever runs this script
docker run --rm --volume "$ALTERED:/source" --workdir /source --env "RUSTUP_TOOLCHAIN=$TOOLCHAIN" "$IMAGE" \
  contract build --features=v2 --locked --package=countersign-vault \
  --meta "bldimg=$IMAGE" --meta bldopt=--features=v2 --meta bldopt=--locked \
  --meta bldopt=--package=countersign-vault --meta "source_sha256=$(sha "$SOURCE")" \
  >"$WORK/impostor.log" 2>&1 || { tail -30 "$WORK/impostor.log" >&2; fail "impostor build failed"; }
docker run --rm --user 0 --volume "$ALTERED:/source" --entrypoint chmod "$IMAGE" -R a+rwX /source   # so you can delete it
IMPOSTOR_WASM="$ALTERED/target/wasm32v1-none/release/countersign_vault.wasm"
echo "impostor  $(sha "$IMPOSTOR_WASM")"
[ "$(stellar countersign recipe --wasm "$IMPOSTOR_WASM" | grep recipe_id)" = "$(stellar countersign recipe --wasm "$V2_WASM" | grep recipe_id)" ] \
  || fail "the impostor should record the same recipe as v2"
ok "the impostor records exactly the recipe that v2 records"

step "2. Three throwaway testnet accounts: the vault's admin and two verifiers"
for name in admin verifier-a verifier-b; do
  stellar keys generate "$name" --fund >>"$LOG" 2>&1 || fail "could not create and fund '$name'"
done
ADMIN="$(stellar keys public-key admin)"
VA="$(stellar keys public-key verifier-a)"
VB="$(stellar keys public-key verifier-b)"
echo "admin       $ADMIN"
echo "verifier A  $VA"
echo "verifier B  $VB"

step "3. Deploy the registry, then the vault with its policy: A and B, both must agree"
REGISTRY="$(send stellar contract deploy --wasm "$REGISTRY_WASM" --source-account admin)"
XLM="$(stellar contract id asset --asset native)"
POLICY="{\"registry\":\"$REGISTRY\",\"threshold\":2,\"verifiers\":[\"$VA\",\"$VB\"]}"
VAULT="$(send stellar contract deploy --wasm "$V1_WASM" --source-account admin -- --admin "$ADMIN" --token "$XLM" --policy "$POLICY")"
echo "registry  $REGISTRY"
echo "vault     $VAULT"
send stellar contract invoke --id "$VAULT" --source-account admin --send=yes -- deposit --from "$ADMIN" --amount 50000000 >/dev/null
ok "deposited 5 XLM into the vault"

step "4. Both verifiers rebuild what is deployed, from the archive, and record what they got"
for verifier in verifier-a verifier-b; do
  verify_expecting 0 --contract "$REGISTRY" --source "$SOURCE" --attest --registry "$REGISTRY" --source-account "$verifier"
  verify_expecting 0 --contract "$VAULT"    --source "$SOURCE" --attest --registry "$REGISTRY" --source-account "$verifier"
done
stellar countersign status --registry "$REGISTRY" --contract "$REGISTRY" --verifier "$VA" --verifier "$VB" --threshold 2 >/dev/null
stellar countersign status --registry "$REGISTRY" --contract "$VAULT"    --verifier "$VA" --verifier "$VB" --threshold 2 >/dev/null

step "5. The admin tries to upgrade the vault to the impostor"
IMPOSTOR="$(send stellar contract upload --wasm "$IMPOSTOR_WASM" --source-account admin)"
upgrade() { stellar contract invoke --id "$VAULT" --source-account admin --send=yes -- upgrade --new_wasm_hash "$1"; }
echo "nobody has looked at it yet:"
refused 5806 upgrade "$IMPOSTOR"
echo "both verifiers follow the recipe it records and get a different wasm:"
for verifier in verifier-a verifier-b; do
  verify_expecting 1 --wasm-hash "$IMPOSTOR" --source "$SOURCE" --attest --registry "$REGISTRY" --source-account "$verifier"
done
stellar countersign status --registry "$REGISTRY" --wasm-hash "$IMPOSTOR" --verifier "$VA" --verifier "$VB" --threshold 2 >/dev/null \
  && fail "the impostor must not count as verified" || true
refused 5806 upgrade "$IMPOSTOR"

step "6. The admin upgrades the vault to the honest v2"
V2="$(send stellar contract upload --wasm "$V2_WASM" --source-account admin)"
echo "before anyone has rebuilt it:"
refused 5806 upgrade "$V2"
verify_expecting 0 --wasm-hash "$V2" --source "$SOURCE" --attest --registry "$REGISTRY" --source-account verifier-a
echo "with one of the two verifiers:"
refused 5806 upgrade "$V2"
verify_expecting 0 --wasm-hash "$V2" --source "$SOURCE" --attest --registry "$REGISTRY" --source-account verifier-b
echo "with both:"
send upgrade "$V2" >/dev/null
UPGRADE_TX="$(grep -o 'tx/[0-9a-f]\{64\}' "$LOG" | tail -1)"
VERSION="$(stellar contract invoke --id "$VAULT" --source-account admin -- version 2>/dev/null)"
BALANCE="$(stellar contract invoke --id "$VAULT" --source-account admin -- balance --of "$ADMIN" 2>/dev/null)"
[ "$VERSION" = 2 ] || fail "the vault reports version $VERSION, expected 2"
[ "$BALANCE" = '"50000000"' ] || fail "the deposit is $BALANCE, expected 50000000"
ok "the vault runs version 2 and still holds the 5 XLM"
stellar countersign status --registry "$REGISTRY" --contract "$VAULT" --verifier "$VA" --verifier "$VB" --threshold 2 >/dev/null

step "7. The admin pays to keep both contracts on the ledger for as long as the network allows"
# Statements, recipes and deposits already live that long: whoever writes one
# pays for it. A contract's own code and instance are its operator's to keep.
MAX_TTL="$(stellar network settings --output json 2>>"$LOG" | grep -o '"max_entry_ttl":[ ]*[0-9]*' | grep -o '[0-9]*$' || true)"
[ -n "$MAX_TTL" ] || fail "could not read max_entry_ttl from the network's settings"
keep() { send stellar contract extend "$@" --ledgers-to-extend "$((MAX_TTL - 1))" --ttl-ledger-only --source-account admin; }
keep --id "$REGISTRY" >/dev/null
keep --wasm-hash "$(sha "$REGISTRY_WASM")" >/dev/null
KEEP_REGISTRY="$(grep -o 'tx/[0-9a-f]\{64\}' "$LOG" | tail -2 | tr '\n' ' ')"
keep --id "$VAULT" >/dev/null
UNTIL="$(keep --wasm-hash "$V2")"
ok "the registry and the vault, code and instance, are paid for until about ledger $UNTIL"

step "Done. Everything above is on testnet:"
cat <<EOF
   registry    $REGISTRY
   vault       $VAULT
   verifier A  $VA
   verifier B  $VB
   impostor wasm  $IMPOSTOR   (two objections recorded, upgrade refused)
   v2 wasm        $V2   (two confirmations recorded, upgrade accepted)

   Ask the registry yourself:
     stellar contract invoke --id $REGISTRY --source-account $VA --network $STELLAR_NETWORK -- \\
       tally_contract --contract $VAULT --verifiers '["$VA","$VB"]'

   The accepted upgrade: $UPGRADE_TX
   Paid to keep the registry's code and instance alive: $KEEP_REGISTRY
   The statements the verifiers recorded, in order:
$(grep -h -o '"attest": "[0-9a-f]\{64\}"' "$WORK"/verify-*.json | sed 's/^/     /')

   Work directory (source archive, built wasm files, logs, throwaway testnet keys): $WORK
   It is about 400 MB; delete it when you are done.
EOF
