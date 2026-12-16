# Countersign

An on-chain record of who rebuilt which Stellar contract from which source, and a guard that lets a contract refuse an upgrade until the verifiers it names have reproduced the new code.

Built for Stellar Hacks: Full Orbit (December 2026). Runs on testnet. Nothing here has been audited.

## The problem

A Soroban contract on the ledger is compiled wasm. [SEP-58](https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0058.md) (draft) lets a wasm record how it was built, so that anyone can rebuild it from source and compare bytes. What happens to the result of that comparison is left open. Today it lands in one service's database, and nothing on the ledger can read it.

Three things from the public record, in the words of the people involved ([SDF discussion 1945](https://github.com/orgs/stellar/discussions/1945), "Contract Verification Registry API"):

- "Why do we not serve this information onchain instead?" (tupui, 2026-06-05)
- "To securely surface multiple verifiers, you need cryptographically signed attestations. Those can be handled off-chain but validated to a signature registered on chain, or they can be tied to an on chain transaction signed by a given verifier identity." (ethanfrey)
- "20 of the 113 contracts I track as verified on StellarExpert have been upgraded to code that has no StellarExpert validation. [...] Every one now runs a different wasm from the one that was validated" (pabl0ramirez, checked 2026-10-11)

SEP-58 itself names "an on-chain registry contract that maps contract id (or wasm hash) to these fields" as one place the fields can live, and says consumers should "aggregate across independent verifiers".

So a "verified" mark describes the code that was checked, the contract can be upgraded away from it the next day, and neither a wallet nor another contract can tell.

## What is here

| Part | What it does |
|---|---|
| `contracts/registry` | Stores build recipes (the SEP-58 fields) and, per verifier and wasm, one statement: "I followed recipe R and got this wasm" or "I followed recipe R and got a different one". No owner, no admin, no upgrade function. Answers `tally(wasm, verifiers)` and `tally_contract(contract, verifiers)` for whichever verifiers the caller names. |
| `contracts/guard` | A library for contract authors. A contract stores a policy (registry, verifiers, how many must agree) and calls `guard::upgrade(new_wasm_hash)` instead of upgrading directly. The upgrade happens only if enough of its verifiers reproduced that wasm from one recipe and none of them got something else. |
| `contracts/vault` | A small example contract that holds deposits and upgrades through the guard. |
| `cli` (`stellar countersign`) | A Stellar CLI plugin for verifiers and authors. `build` builds from a source archive in a pinned image and records the recipe in the wasm. `verify` rebuilds a wasm from its recipe, compares, and with `--attest` records the result. `status` asks the registry what your verifiers say. `recipe` prints what a wasm records. |
| `crates/sep58` | The SEP-58 field formats as plain matchers, shared by the contract and the tool. |

The reader chooses whom to believe. The registry never decides that a contract "is verified"; it counts the statements of the verifiers you name.

## How to run

One command, from a fresh clone:

```sh
./scripts/demo.sh
```

It needs `cargo`, `stellar` (CLI 30.0.1), `docker`, `git` and `curl` on a Linux x86-64 machine, and takes eight to ten minutes, most of it compiling inside the container. It uses throwaway testnet accounts kept in a temporary directory; your own Stellar identities are not touched. No environment variables are required. `STELLAR_NETWORK` (default `testnet`) may be set.

What it does, in order: builds the registry and the vault from a source archive in the pinned image; deploys both; has two verifiers rebuild and record what is deployed; tries to upgrade the vault to an impostor wasm that records the honest recipe but was built from altered source (refused, and both verifiers' rebuilds are recorded as objections); then upgrades to the honest next version (refused with zero and with one confirmation, accepted with two, deposit intact).

Other commands:

```sh
./scripts/check.sh                 # format, lints as errors, all 193 tests
./scripts/prove-cache-refusal.sh   # see "A rebuild is not automatically a build from source"
./scripts/measure.sh               # the cost table below, measured again on testnet
```

## On testnet

From a run of `./scripts/demo.sh` at commit `<<COMMIT>>` on <<DATE>>:

| What | Where |
|---|---|
| Registry | `<<REGISTRY>>` |
| Vault (now running v2) | `<<VAULT>>` |
| Verifier A | `<<VA>>` |
| Verifier B | `<<VB>>` |
| Impostor wasm, refused | `<<IMPOSTOR>>` |
| v2 wasm, accepted | `<<V2>>` |
| The accepted upgrade | transaction `<<UPGRADE_TX>>` |
| Statements (A and B: registry, vault v1, impostor, v2) | transactions <<ATTEST_TXS>> |

Ask the registry yourself:

```sh
stellar contract invoke --id <<REGISTRY>> --source-account <<VA>> --network testnet -- \
  tally_contract --contract <<VAULT>> --verifiers '["<<VA>>","<<VB>>"]'
stellar contract invoke --id <<REGISTRY>> --source-account <<VA>> --network testnet -- \
  tally --wasm_hash <<IMPOSTOR>> --verifiers '["<<VA>>","<<VB>>"]'
```

The first answers two confirmations, the second two objections. A refused upgrade leaves no transaction: the refusal happens in simulation and nothing is submitted. What the ledger shows instead is that the vault never ran the impostor, and the two objections.

## Status

| | |
|---|---|
| Works, and the demo exercises it on testnet | Recipes and statements in the registry; tallies for a wasm and for a live contract; the guard's refusal and acceptance; building, verifying and attesting with the tool; objections. |
| Works, covered by tests only | A statement being retracted or replaced; `renew`; the guard's separate error for "enough confirmations but someone objects" (5807); policies of up to 16 verifiers; refusal of malformed recipes. |
| Simulated in the demo | Independence. Both verifiers run on the one machine. Independent verifiers are different people's machines; nothing here makes two accounts independent. |
| Not done | A recipe with its own build command (`bldarg`) is stored but the tool will not rebuild it: it replays `stellar contract build` only. `.zip` archives. Any web page. Mainnet. A public download link (`source_uri`) in this deployment's recipes: the archive is `git archive` of the commit above. |
| Not tested | Rebuilding on an ARM machine (the image is pinned to its linux/amd64 build). Docker that runs containers as root. |

## What a confirmation means

A confirmation says: this verifier ran the recipe's build, in the recipe's image, on the archive with the recipe's hash, and got this wasm, byte for byte. It does not say the source is safe, that the image is honest, or that the verifier is. Read the source; choose verifiers you have reason to believe; prefer several.

The guard fails closed. A missing, expired or retracted statement counts as silence, and silence never passes. Statements live for the longest the network allows (about 180 days) and anyone can call `renew` to extend one.

Callers pay for their own entries and nothing else. The registry does not extend its own lifetime at its callers' expense; whoever depends on it keeps it alive with `stellar contract extend`, as with any contract.

## A rebuild is not automatically a build from source

`./scripts/prove-cache-refusal.sh` shows this on your machine in about three minutes. An author builds altered code once, puts the innocent source file back, and publishes an archive that also contains the build directory. A verifier who unpacks that archive and replays the recorded command, exactly as SEP-58's appendix A shows, gets the altered code back: cargo finds its own bookkeeping, compiles none of the project's crates, and the "reproduced" wasm is byte for byte the one from the altered source. Measured here with cargo 1.100.1 in `stellar/stellar-cli:30.0.1`.

The tool asks the image's own cargo where the build will write (`cargo metadata`) and refuses an archive that already contains that directory. Checking for wasm files that were present before the build is not enough: the script's second half leaves the finished wasm out of the archive, the wasm then appears during the build, and it is still the altered code.

The tool also checks the archive's hash before unpacking, refuses entries that would be written outside the unpack directory or through a link, never follows links, accepts images only from repositories the verifier names (by default `docker.io/stellar/stellar-cli`), and pins the image's own Rust toolchain. The build still runs code from the archive inside a container. A container is not a wall; run verifiers on machines you can throw away.

## Cost

Worst case, by simulation on testnet on 2026-12-16 (`./scripts/measure.sh`). Percentages are of the network's per-transaction limit.

| call | instructions | ledger entries | bytes written | resource fee (XLM) |
|---|---|---|---|---|
| propose, the largest recipe the registry stores | 9,441,442 (2.4%) | 3 (0.8%) | 13,748 (10.4%) | 16.4002 |
| propose, a typical recipe | 754,570 (0.2%) | 3 (0.8%) | 428 (0.3%) | 0.5115 |
| attest, a verifier's first statement about a wasm | 691,999 (0.2%) | 4 (1.0%) | 316 (0.2%) | 0.3780 |
| attest, replacing a statement | 712,559 (0.2%) | 4 (1.0%) | 316 (0.2%) | 0.0011 |
| tally, 16 verifiers named, all with statements | 2,518,471 (0.6%) | 18 (4.5%) | 0 | 0.0015 |
| vault upgrade through the guard, policy of 16 of 16 | 3,132,301 (0.8%) | 21 (5.2%) | 1,100 (0.8%) | 0.0016 |

Most of a first statement's fee is rent for keeping it on the ledger for 180 days.

## For contract authors

```rust
use countersign_guard::{self as guard, Policy};

pub fn upgrade(env: Env, new_wasm_hash: BytesN<32>) {
    admin(&env).require_auth();
    guard::upgrade(&env, &new_wasm_hash); // panics unless the policy's verifiers reproduced it
}
```

`guard::set_policy` stores the policy; `guard::require_verified_contract(&env, &other)` applies the same rule to a contract you are about to depend on. Errors are 5801 to 5808 (`contracts/guard/src/lib.rs`); 5806 is "not enough confirmations", 5807 is "a verifier objects".

## Earlier work, and what is different here

Recording a verifier's result on the ledger is not a new idea, and this is not the first design for it.

The nearest design is a proposal by the Stellar Registry team with Runtime Verification ([architecture](https://github.com/stellar-registry/rfps/blob/main/source-verification/technical-architecture-highlevel.md), June 2026; submitted to SCF #44 and listed there as not awarded). In it, verifiers submit signed claims to an on-chain verification contract, "Authorization gates who may register build info and who may submit claims", and "What counts as 'verified' is decided at the read layer — not by the verifier, not by the contracts", through an off-chain index and API. I found no contract for it in that team's repositories; their registry's "verified build" badge today asks StellarExpert.

Countersign makes the opposite choice on those two points, for one reason: a contract cannot call an API. Anyone may write a statement, and the count is taken on the ledger, over the verifiers the caller names, so that a contract can act on it at the moment it is asked to upgrade. That upgrade check, and the working code behind it, is what is new here. The rest is plumbing others have also designed.

Others in the same area:

- Hosted services that rebuild and keep results off the ledger: [soroverify-verifier](https://github.com/soroverify/soroverify-verifier) (signs each verifier's result, so a record can be checked without trusting its database), [57blocks/soroban-verification-service](https://github.com/57blocks/soroban-verification-service) (aggregates across a list of trusted verifiers through an API), [bleu/scf-contract-source-verification](https://github.com/bleu/scf-contract-source-verification), [SourceProof](https://github.com/shilpachittara/SourceProof), [stellar-scan-verify](https://github.com/coredevdave-cmd/stellar-scan-verify), and StellarExpert's validation. Any of them could write its results into this registry.
- SDF's experimental [verify plugin](https://github.com/stellar-experimental/stellar-contract-verify-plugin) rebuilds locally; [contract-verifications](https://github.com/stellar-experimental/contract-verifications) keeps daily results as files in a repository.
- On the ledger: [soroban-verify](https://github.com/eogenyi23-creator/soroban-verify) records a claim about where a wasm came from, under an admin who can revoke it, and does not rebuild. [REPORT-CARD](https://github.com/Hovibby/REPORT-CARD) folds audit attestations, static analysis and a source check into one A-to-F grade that a contract can read; auditors are admitted by a council.
- soroverify's README names a project called SoroSeal as offering "on-chain certification" at deploy time. I could not find its code or site, so I cannot compare.
- "Stellar Registry" is a registry of published packages. This project's registry contract is a different thing with an unluckily similar name.

Why there is no "verified" badge to paste into a page: a badge that was true last week is the problem described at the top. `stellar countersign status` asks the ledger each time.

How this list was made, on 2026-12-16. GitHub CLI: `gh search repos "sep-58"`, `gh search repos soroban "source verification"`, `gh search repos soroban "reproducible build" registry`, `gh search repos stellar contract "verified source"`, `gh search repos soroseal`, `gh search repos soroban attestation registry wasm`, `gh search code "bldimg" "source_sha256"`, `gh search code "tally_contract" soroban`, `gh search code "verify_source" soroban`, `gh search code "update_current_contract_wasm" "reproduc"`. Web search: "SoroSeal Soroban deterministic builds on-chain certification contract verification Stellar" and "Soroban contract refuse upgrade unless wasm source verified on-chain registry verifiers attest reproducible build". Then the README of each project named above, and the proposal's architecture document. None of them has a contract refuse an upgrade on verifiers' rebuild results. A search finds what is public and indexed; it cannot show that nobody has built this.

## Claims, and what shows each one

| Claim | Shown by | Judging line |
|---|---|---|
| A contract refuses an upgrade until its named verifiers reproduced the wasm, then accepts it | `./scripts/demo.sh` steps 5 and 6; on testnet above; `cargo test -p countersign-guard` (23 tests, one a 300-case property) | Working product, Innovation |
| A wasm that records an honest recipe but was built from altered source is caught, and the objections are on the ledger | `./scripts/demo.sh` step 5; the second `tally` call above | Working product |
| The tally is what counting by hand gives, whatever the order of the verifiers | `cargo test -p countersign-registry tally` (property test against a slow model) | Code quality |
| The recipe id the tool computes offline is the id the contract computes | `fixtures/recipe_ids.json`, read by a test on each side | Code quality |
| The field formats are exactly SEP-58's | `cargo test -p sep58` (six properties, 4,000 cases each, against the SEP's own regular expressions) | Code quality |
| A naive rebuild can be fooled by an archive that carries a build directory, with or without the finished wasm in it; the tool refuses both | `./scripts/prove-cache-refusal.sh` | Innovation, Code quality |
| Every call stays under 11% of any network limit at its worst | `./scripts/measure.sh` | Working product |
| Two rebuilds on different paths give the same bytes | Every `verify` in the demo is a fresh rebuild in a new directory | Working product |
| People want this | The quotes at the top are requests and measurements, not users. **Unproven** until someone in that discussion answers. | Market fit |

## The event's rules

| Rule (quoted from the event page, read 2026-12-16) | Where it is met |
|---|---|
| "A public GitHub, GitLab or Bitbucket repository with your full source code and a clear README: what it does, who it is for, and how to run it. If something is unfinished or mocked, say so." | This file; "Status" |
| "Testnet or mainnet, your choice. Include your contract IDs or a few transaction hashes so judges can verify it." | "On testnet" |
| "put your setup steps, any environment variables (no secrets) and the one command that starts your demo in a 'How to run' section of your README or an AGENTS.md file" | "How to run"; `AGENTS.md` |
| "Only work done during the submission period is scored." | `git log --format='%ad %s' --date=iso-strict`: every commit is dated 2026-12-16 or later |
| "It must not [...] expose secrets or private keys" | No key is ever written into the repository; the scripts generate throwaway testnet keys in a temporary directory. `git grep -nE 'S[A-Z2-7]{55}'` finds nothing. |
| "hidden or misleading content meant to influence how a submission is evaluated, fake or borrowed on-chain evidence, and using several accounts" | Nothing hidden. Every on-chain reference above comes from the demo script, which you can run. `scripts/measure.sh` creates statements that no rebuild stands behind, on an instance of its own, and says so; that instance is not cited as evidence. |

## Licence

Apache-2.0. See `LICENSE`.
