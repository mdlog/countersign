#!/usr/bin/env bash
# The whole thing, end to end, on Stellar testnet, with throwaway accounts.
#
#   1. The author builds the registry and the example vault from a source
#      archive, inside the pinned Stellar CLI image, so each wasm records its
#      own recipe. And an impostor: the same recipe, altered code.
#   2. Deploy the registry and the vault. The vault's policy: two verifiers,
#      both must agree.
#   3. Two verifiers start watching. Each rebuilds what is deployed and records
#      what it got.
#   4. The admin asks for two new wasm files to be checked, the impostor and
#      the honest next version. The vault refuses both until the verifiers have
#      looked; then it refuses the impostor, which both object to, and takes
#      the honest one. Deposits stay where they are.
#   5. The admin adds a third verifier. That has to be announced first, and
#      cannot take effect before the notice period is over.
#   6. Pay to keep both contracts on the ledger for about 180 days.
#
# Needs: cargo, stellar (CLI 30.x), docker, git, curl. Takes four to ten
# minutes, most of it compiling in containers. Keys are generated into a
# temporary directory of their own; your Stellar identities are not touched.
#
# Both verifiers run on this one machine here. That shows the mechanism, not
# independence: independent verifiers are different people's machines.
set -euo pipefail
cd "$(dirname "$0")/.."

IMAGE="docker.io/stellar/stellar-cli:30.0.1@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb"
# How long the vault's depositors are told before its verifiers change. A
# minute, so that this script can show it. A real vault would say days.
NOTICE=60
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

# Wait for background jobs, and stop if one of them failed.
all_done() { local job; for job in "$@"; do wait "$job" || fail "a step above did not finish"; done; }

# One look at the ledger by a verifier: rebuild whatever it has not checked
# yet, and record the results. The build log goes to a file.
look() { # look <verifier> <pass>
  local out="$WORK/$1-$2"
  stellar countersign watch --once --registry "$REGISTRY" --source-account "$1" --look-back 1000 \
    --contract "$REGISTRY" --contract "$VAULT" --author "$ADMIN" --source-dir "$WORK/archives" >"$out.json" 2>"$out.log" \
    || { tail -30 "$out.log" >&2; fail "$1 could not check everything (see $out.log)"; }
  grep -E '^(wasm |REPRODUCED|MISMATCH|recorded)' "$out.log" | sed "s/^/   $1: /"
}
status() { stellar countersign status "$@" 2>&1 >/dev/null | sed 's/^/   /'; return "${PIPESTATUS[0]}"; }

step "0. Build the tool and put it on the PATH as a Stellar CLI plugin"
cargo install --quiet --locked --path cli --root "$WORK/tool" 2>"$WORK/tool.log" \
  || { tail -30 "$WORK/tool.log" >&2; fail "could not build the tool"; }
export PATH="$WORK/tool/bin:$PATH"
stellar countersign --version

step "1. Pack the source; build the contracts from the archive in the pinned image, and an impostor"
mkdir "$WORK/archives"
COMMIT="$(git rev-parse --short=12 HEAD)"   # once: HEAD may move while this runs
git archive --format=tar.gz --prefix=countersign-src/ "$COMMIT" >"$WORK/source.tar.gz"
SOURCE_SHA="$(sha "$WORK/source.tar.gz")"
SOURCE="$WORK/archives/$SOURCE_SHA.tar.gz"      # verifiers look archives up by hash
mv "$WORK/source.tar.gz" "$SOURCE"
echo "commit $COMMIT, source archive sha256: $SOURCE_SHA"
build() { # build <out-dir> <options...>
  local out="$1"; shift
  stellar countersign build --source "$SOURCE" --image "$IMAGE" "$@" --out-dir "$out" >"$out.json" 2>"$out.log" \
    || { tail -30 "$out.log" >&2; fail "build failed, see $out.log"; }
}
# The impostor records exactly the recipe of the honest v2, but its withdraw no
# longer asks the account's owner to sign.
ALTERED="$WORK/altered/countersign-src"
IMPOSTOR_WASM="$ALTERED/target/wasm32v1-none/release/countersign_vault.wasm"
impostor() {
  mkdir "$WORK/altered" && tar -xzf "$SOURCE" -C "$WORK/altered"
  [ "$(grep -c '^        to\.require_auth();$' "$ALTERED/contracts/vault/src/lib.rs")" = 1 ] \
    || fail "the line to alter was not found exactly once"
  sed -i.orig '/^        to\.require_auth();$/d' "$ALTERED/contracts/vault/src/lib.rs"
  local toolchain; toolchain="$(docker run --rm --entrypoint rustup "$IMAGE" default | cut -d' ' -f1)"
  chmod -R a+rwX "$ALTERED"     # the image builds as uid 1000, whoever runs this script
  docker run --rm --volume "$ALTERED:/source" --workdir /source --env "RUSTUP_TOOLCHAIN=$toolchain" "$IMAGE" \
    contract build --features=v2 --locked --package=countersign-vault \
    --meta "bldimg=$IMAGE" --meta bldopt=--features=v2 --meta bldopt=--locked \
    --meta bldopt=--package=countersign-vault --meta "source_sha256=$SOURCE_SHA" \
    >"$WORK/impostor.log" 2>&1 || { tail -30 "$WORK/impostor.log" >&2; fail "impostor build failed"; }
  docker run --rm --user 0 --volume "$ALTERED:/source" --entrypoint chmod "$IMAGE" -R a+rwX /source   # so you can delete it
}
docker pull --quiet "$IMAGE" >/dev/null
build "$WORK/registry" --opt=--locked --opt=--package=countersign-registry & B1=$!
build "$WORK/v1"       --opt=--locked --opt=--package=countersign-vault & B2=$!
build "$WORK/v2"       --opt=--locked --opt=--package=countersign-vault --opt=--features=v2 & B3=$!
impostor & B4=$!
all_done $B1 $B2 $B3 $B4
REGISTRY_WASM="$WORK/registry/countersign_registry.wasm"
V1_WASM="$WORK/v1/countersign_vault.wasm"
V2_WASM="$WORK/v2/countersign_vault.wasm"
echo "registry  $(sha "$REGISTRY_WASM")"
echo "vault v1  $(sha "$V1_WASM")"
echo "vault v2  $(sha "$V2_WASM")"
echo "impostor  $(sha "$IMPOSTOR_WASM")"
[ "$(stellar countersign recipe --wasm "$IMPOSTOR_WASM" | grep recipe_id)" = "$(stellar countersign recipe --wasm "$V2_WASM" | grep recipe_id)" ] \
  || fail "the impostor should record the same recipe as v2"
ok "the impostor records exactly the recipe that v2 records"

step "2. Throwaway testnet accounts, the registry, and the vault with its policy: A and B, both must agree"
for name in admin verifier-a verifier-b verifier-c; do
  stellar keys generate "$name" --fund >>"$LOG" 2>&1 || fail "could not create and fund '$name'"
done
ADMIN="$(stellar keys public-key admin)"
VA="$(stellar keys public-key verifier-a)"
VB="$(stellar keys public-key verifier-b)"
VC="$(stellar keys public-key verifier-c)"
REGISTRY="$(send stellar contract deploy --wasm "$REGISTRY_WASM" --source-account admin)"
XLM="$(stellar contract id asset --asset native)"
policy() { printf '{"notice":%s,"registry":"%s","threshold":2,"verifiers":[%s]}' "$NOTICE" "$REGISTRY" "$1"; }
VAULT="$(send stellar contract deploy --wasm "$V1_WASM" --source-account admin -- --admin "$ADMIN" --token "$XLM" --policy "$(policy "\"$VA\",\"$VB\"")")"
vault() { stellar contract invoke --id "$VAULT" --source-account admin "$@"; }
echo "admin       $ADMIN"
echo "verifier A  $VA"
echo "verifier B  $VB"
echo "registry    $REGISTRY"
echo "vault       $VAULT"
send vault --send=yes -- deposit --from "$ADMIN" --amount 50000000 >/dev/null
ok "deposited 5 XLM into the vault"

step "3. The verifiers' first look: each rebuilds the registry and the vault, and records what it got"
look verifier-a 1 & L1=$!
look verifier-b 1 & L2=$!
all_done $L1 $L2
status --contract "$VAULT" || fail "the vault should count as verified"

step "4. The admin puts two wasm files on the network, the impostor and the honest v2, and asks for a check"
IMPOSTOR="$(send stellar contract upload --wasm "$IMPOSTOR_WASM" --source-account admin)"
V2="$(send stellar contract upload --wasm "$V2_WASM" --source-account admin)"
send stellar countersign request --registry "$REGISTRY" --wasm-hash "$IMPOSTOR" --source-account admin >"$WORK/request-impostor.json"
send stellar countersign request --registry "$REGISTRY" --wasm-hash "$V2" --source-account admin >"$WORK/request-v2.json"
upgrade() { vault --send=yes -- upgrade --new_wasm_hash "$1"; }
echo "nobody has looked yet. Upgrade to the impostor:"
refused 5806 upgrade "$IMPOSTOR"
echo "upgrade to v2:"
refused 5806 upgrade "$V2"
look verifier-a 2
echo "one of two verifiers has looked. Upgrade to v2:"
refused 5806 upgrade "$V2"
look verifier-b 2
echo "both have. Upgrade to the impostor:"
refused 5806 upgrade "$IMPOSTOR"
tally="$(stellar contract invoke --id "$REGISTRY" --source-account admin -- tally --wasm_hash "$IMPOSTOR" --verifiers "[\"$VA\",\"$VB\"]" 2>/dev/null)"
grep -q '"objections":2' <<<"$tally" || fail "expected both verifiers to object to the impostor, got $tally"
ok "the ledger has two objections to the impostor"
echo "upgrade to v2:"
send upgrade "$V2" >/dev/null
UPGRADE_TX="$(grep -o 'tx/[0-9a-f]\{64\}' "$LOG" | tail -1 | cut -c4-)"
VERSION="$(vault -- version 2>/dev/null)"
BALANCE="$(vault -- balance --of "$ADMIN" 2>/dev/null)"
[ "$VERSION" = 2 ] || fail "the vault reports version $VERSION, expected 2"
[ "$BALANCE" = '"50000000"' ] || fail "the deposit is $BALANCE, expected 50000000"
ok "the vault runs version 2 and still holds the 5 XLM"

step "5. The admin adds a third verifier: two of A, B and C"
send vault --send=yes -- announce_policy --policy "$(policy "\"$VA\",\"$VB\",\"$VC\"")" >/dev/null
ANNOUNCE_TX="$(grep -o 'tx/[0-9a-f]\{64\}' "$LOG" | tail -1 | cut -c4-)"
ANNOUNCED=$SECONDS
echo "announced. Everyone can see it, and it is not in force:"
status --contract "$VAULT" || fail "the vault should still count as verified"
adopt() { vault --send=yes -- adopt_policy; }
refused 5812 adopt

step "6. Meanwhile, the admin pays to keep both contracts on the ledger for as long as the network allows"
# Statements, recipes and deposits already live that long: whoever writes one
# pays for it. A contract's own code and instance are its operator's to keep.
MAX_TTL="$(stellar network settings --output json 2>>"$LOG" | grep -o '"max_entry_ttl":[ ]*[0-9]*' | grep -o '[0-9]*$' || true)"
[ -n "$MAX_TTL" ] || fail "could not read max_entry_ttl from the network's settings"
keep() { send stellar contract extend "$@" --ledgers-to-extend "$((MAX_TTL - 1))" --ttl-ledger-only --source-account admin; }
keep --id "$REGISTRY" >/dev/null
keep --wasm-hash "$(sha "$REGISTRY_WASM")" >/dev/null
KEEP_REGISTRY="$(grep -o 'tx/[0-9a-f]\{64\}' "$LOG" | tail -2 | cut -c4- | tr '\n' ' ')"
keep --id "$VAULT" >/dev/null
UNTIL="$(keep --wasm-hash "$V2")"
ok "the registry and the vault, code and instance, are paid for until about ledger $UNTIL"

while [ $((SECONDS - ANNOUNCED)) -le $((NOTICE + 6)) ]; do sleep 2; done     # the ledger's clock moves in steps of about five seconds
echo "the notice period is over:"
send adopt >/dev/null
ADOPT_TX="$(grep -o 'tx/[0-9a-f]\{64\}' "$LOG" | tail -1 | cut -c4-)"
status --contract "$VAULT" || fail "the vault should count as verified under the new policy"
ok "the vault now trusts two of A, B and C"

cat >"$WORK/deployment.json" <<EOF
{
  "network": "$STELLAR_NETWORK",
  "date": "$(date -u +%Y-%m-%d)",
  "commit": "$COMMIT",
  "source_sha256": "$SOURCE_SHA",
  "registry": "$REGISTRY",
  "registry_wasm": "$(sha "$REGISTRY_WASM")",
  "vault": "$VAULT",
  "admin": "$ADMIN",
  "verifier_a": "$VA",
  "verifier_b": "$VB",
  "verifier_c": "$VC",
  "v1": "$(sha "$V1_WASM")",
  "v2": "$V2",
  "impostor": "$IMPOSTOR",
  "upgrade_tx": "$UPGRADE_TX",
  "announce_tx": "$ANNOUNCE_TX",
  "adopt_tx": "$ADOPT_TX"
}
EOF

step "Done. Everything above is on $STELLAR_NETWORK:"
cat "$WORK/deployment.json"
cat <<EOF

   To make this the deployment that the web page and the other scripts use:
     cp $WORK/deployment.json deployment.json
   Ask the ledger yourself:
     stellar countersign status --network $STELLAR_NETWORK --contract $VAULT

   Paid to keep the registry's code and instance alive: $KEEP_REGISTRY
   The statements the verifiers recorded:
$(for v in a b; do grep -h -o '"attest":"[0-9a-f]\{64\}"' "$WORK/verifier-$v"-[12].json | sed "s/^/     verifier $v /"; done)

   Work directory (source archive, built wasm files, logs, throwaway testnet keys): $WORK
   It is about 200 MB; delete it when you are done.
EOF
