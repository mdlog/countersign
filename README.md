# Countersign

An on-chain record of who rebuilt which Stellar contract from which source, and a guard that lets a contract refuse an upgrade until the verifiers it names have reproduced the new code.

Who it is for: teams that run an upgradeable contract holding other people's money, who want users to see that an upgrade cannot be slipped past the verifiers they named; and the people who already rebuild contracts to check them, whose results no contract can read today. Nobody in either group has used it yet.

Built for Stellar Hacks: Full Orbit (December 2026). Runs on testnet. Nothing here has been audited.

## The problem

A Soroban contract on the ledger is compiled wasm. [SEP-58](https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0058.md) (draft) lets a wasm record how it was built, so that anyone can rebuild it from source and compare bytes. What happens to the result of that comparison is left open. Today it lands in a service's database or in files in a repository, where no contract can read it.

Three things from the public record, in the words of the people involved ([SDF discussion 1945](https://github.com/orgs/stellar/discussions/1945), "Contract Verification Registry API"):

- "Why do we not serve this information onchain instead? [...] Also if onchain that opens many possibilities with cross contract calls." (tupui, 2026-06-05)
- "To securely surface multiple verifiers, you need cryptographically signed attestations. Those can be handled off-chain but validated to a signature registered on chain, or they can be tied to an on chain transaction signed by a given verifier identity." (ethanfrey, 2026-06-09)
- "20 of the 113 contracts I track as verified on StellarExpert have been upgraded to code that has no StellarExpert validation. [...] Every one now runs a different wasm from the one that was validated" (pabl0ramirez, checked 2026-10-11)

SEP-58 itself names "an on-chain registry contract that maps contract id (or wasm hash) to these fields" as one place the fields can live, and says consumers should "aggregate across independent verifiers".

So a "verified" mark describes the code that was checked. The contract can be upgraded away from it the next day, nothing in the upgrade asks whether anyone has rebuilt the new code, and no contract can read the answer.

## What is here

| Part | What it does |
|---|---|
| `contracts/registry` | Stores build recipes (the SEP-58 fields) and, per verifier and wasm, one statement: "I followed recipe R and got this wasm" or "I followed recipe R and got a different one". No owner, no admin, no upgrade function. Answers `tally(wasm, verifiers)` and `tally_contract(contract, verifiers)` for whichever verifiers the caller names. |
| `contracts/guard` | A library for contract authors. A contract stores a policy (registry, verifiers, how many must agree) and calls `guard::upgrade(new_wasm_hash)` instead of upgrading directly. The upgrade happens only if enough of its verifiers reproduced that wasm from one recipe and none of them got something else from that recipe. |
| `contracts/vault` | A small example contract that holds deposits and upgrades through the guard. |
| `cli` (`stellar countersign`) | A Stellar CLI plugin for verifiers and authors. `build` builds from a source archive in a pinned image and records the recipe in the wasm. `verify` rebuilds a wasm from its recipe, compares, and with `--attest` records the result. `status` asks the registry what your verifiers say. `recipe` prints what a wasm records. |
| `crates/sep58` | The SEP-58 field formats as plain matchers, shared by the contract and the tool. |

The reader chooses whom to believe. The registry never decides that a contract "is verified"; it counts the statements of the verifiers you name.

## How to run

One command, from a fresh clone:

```sh
./scripts/demo.sh
```

It needs `cargo` (through rustup, which picks up the pinned toolchain), a C linker, `stellar` (CLI 30.0.1), `docker`, `git` and `curl` on a Linux x86-64 machine, and takes nine to thirteen minutes, most of it compiling inside the container. It uses throwaway testnet accounts kept in a temporary directory; your own Stellar identities are not touched. No environment variables are required. `STELLAR_NETWORK` (default `testnet`) may be set.

If you do not have that version of the Stellar CLI, take it out of the pinned image the demo uses anyway (on a minimal Debian or Ubuntu it also needs the package `libdbus-1-3`):

```sh
id="$(docker create "$(grep -m1 '^IMAGE=' scripts/demo.sh | cut -d'"' -f2)")"
mkdir -p ~/.local/bin && docker cp "$id:/usr/local/bin/stellar" ~/.local/bin/stellar && docker rm "$id"
export PATH="$HOME/.local/bin:$PATH"
```

What the demo does, in order: builds the registry and the vault from a source archive in the pinned image; deploys both; has two verifiers rebuild and record what is deployed; tries to upgrade the vault to an impostor wasm that records the honest recipe but was built from altered source (refused, and both verifiers' rebuilds are recorded as objections); then upgrades to the honest next version (refused with zero and with one confirmation, accepted with two, deposit intact); and last, pays to keep both contracts on the ledger for about 180 days.

Other commands:

```sh
./scripts/check.sh                 # format, lints as errors, all 201 tests
./scripts/prove-cache-refusal.sh   # see "A rebuild is not automatically a build from source"
./scripts/verify-deployed.sh       # rebuild the contracts deployed below and compare them with the ledger
./scripts/measure.sh               # the cost table below, measured again on testnet
```

## On testnet

From a run of `./scripts/demo.sh` at commit `e49f894` on 2026-12-17. It ran in this repository's CI ([run 50012277373](https://github.com/mdlog/countersign/actions/runs/50012277373)), on a GitHub machine that had none of this project on it before:

| What | Where |
|---|---|
| Registry | `CC33Z6BWSGULYFHJX6OCVUDZG2BSZ6RCRU4PZVHQWFW6RFARRLRPD2XD` |
| Vault (now running v2) | `CDYEOIZONADKQE5FBITEMVIUCSRGRWDYLW4VJQYFMVGMCIGZ2H2CA3CV` |
| Verifier A | `GCCRGTNGWF677PRELPVSG4FAPYJ6ASFSJWKPEDZKAXGPCOJYUI4SWUXI` |
| Verifier B | `GBPDY3HSLAIBYZPMDM4MEN4FAQFCHGE4YAJ3G2W6SDCC4VUI3NAUISKJ` |
| Impostor wasm, refused | `1a5b4df56c91ce6262b0657fc0116235f4e9ff4550da2455b14880df11980bba` |
| v2 wasm, accepted | `6e1f9f90a5e47bf7f9c9065cb20cad743079e345dd37f17c3d363844c6487f04` |
| The accepted upgrade | transaction `797429e829c07406d2634350a4681ee9956f68a25d4b7b34b6f799e448467fcf` |

The eight statements, as transactions, in the order they were recorded:

- `6f6a4dd65151fe079af16719d061dc70dd2d73bf0054280319fa115e29ee1496` (A, the registry's own wasm: reproduced)
- `e3204a93703bde45c8de397cd307abf4b4dbd308e15691d0c1c9d46a5dfe7bda` (A, the vault's first wasm: reproduced)
- `02d0d2041efbf0a09dbb86a00cee1003e5b43f61fa5d81e0caca4f14a3a1c189` (B, the registry's own wasm: reproduced)
- `e5c8f106f347afdcfa8854896efe7cf97bd2e42f9c315e307aa3b0038f3c4adc` (B, the vault's first wasm: reproduced)
- `d47ab81ab75963091dce299771bc7cf6728f2e0e4e3416d673c104c977bbb663` (A, the impostor: got a different wasm)
- `f64050d7fc76527fe121f16cc18ec59250304e7ea210a4b5a4a5f7ba141ee013` (B, the impostor: got a different wasm)
- `26f184e876cbad230bca00056f3527065c26cee8bf00b1da51b628453b04ac7c` (A, v2: reproduced)
- `75e6d9149b8c2828d24b22e44b88b5d4622396db83eafb7cb5671a41b738f25a` (B, v2: reproduced)

Each resolves at `https://horizon-testnet.stellar.org/transactions/<hash>`.

Ask the registry yourself:

```sh
stellar contract invoke --id CC33Z6BWSGULYFHJX6OCVUDZG2BSZ6RCRU4PZVHQWFW6RFARRLRPD2XD --source-account GCCRGTNGWF677PRELPVSG4FAPYJ6ASFSJWKPEDZKAXGPCOJYUI4SWUXI --network testnet -- \
  tally_contract --contract CDYEOIZONADKQE5FBITEMVIUCSRGRWDYLW4VJQYFMVGMCIGZ2H2CA3CV --verifiers '["GCCRGTNGWF677PRELPVSG4FAPYJ6ASFSJWKPEDZKAXGPCOJYUI4SWUXI","GBPDY3HSLAIBYZPMDM4MEN4FAQFCHGE4YAJ3G2W6SDCC4VUI3NAUISKJ"]'
stellar contract invoke --id CC33Z6BWSGULYFHJX6OCVUDZG2BSZ6RCRU4PZVHQWFW6RFARRLRPD2XD --source-account GCCRGTNGWF677PRELPVSG4FAPYJ6ASFSJWKPEDZKAXGPCOJYUI4SWUXI --network testnet -- \
  tally --wasm_hash 1a5b4df56c91ce6262b0657fc0116235f4e9ff4550da2455b14880df11980bba --verifiers '["GCCRGTNGWF677PRELPVSG4FAPYJ6ASFSJWKPEDZKAXGPCOJYUI4SWUXI","GBPDY3HSLAIBYZPMDM4MEN4FAQFCHGE4YAJ3G2W6SDCC4VUI3NAUISKJ"]'
```

The first answers two confirmations, the second two objections. A refused upgrade leaves no transaction: the refusal happens in simulation and nothing is submitted. What the ledger shows instead is that the vault never ran the impostor, and the two objections.

### From this repository to the deployed code

The registry and the vault above run code built from commit `e49f894`. To check that on your own machine, with no account and nothing sent to the network:

```sh
./scripts/verify-deployed.sh
```

It packs that commit, lets the tool rebuild both contracts and compares them with what the ledger holds. By hand, the same thing is:

```sh
cargo install --locked --path cli     # puts stellar-countersign on the PATH; the Stellar CLI finds it as a plugin
git archive --format=tar.gz --prefix=countersign-src/ e49f894 > source.tar.gz
stellar countersign verify --network testnet --source source.tar.gz --contract CDYEOIZONADKQE5FBITEMVIUCSRGRWDYLW4VJQYFMVGMCIGZ2H2CA3CV
stellar countersign verify --network testnet --source source.tar.gz --contract CC33Z6BWSGULYFHJX6OCVUDZG2BSZ6RCRU4PZVHQWFW6RFARRLRPD2XD
```

Each prints `REPRODUCED` and exits 0. This has been done across machines in both directions: the contracts above were built by the CI machine and rebuilt on my desktop, and an earlier pair, built on my desktop at commit `4f3a3c5`, was rebuilt by the CI machine in that same run. The archive's SHA-256 is `d7e3ea2ce2de8159f7ce1dbd9bfd0706d5c717b60396ba88c72cddcbbdf64472`, the value recorded inside both deployed wasm files; git 2.56.1 on the CI machine and git 2.43.0 on mine both produce it. If your git packs the commit differently, the tool stops at the hash check and says so; it does not report a mismatch.

## Status

| | |
|---|---|
| Works, and the demo exercises it on testnet | Recipes and statements in the registry; tallies for a wasm and for a live contract; the guard's refusal and acceptance; building, verifying and attesting with the tool; objections. |
| Works, covered by tests only | A statement being retracted or replaced; `renew`; the guard's separate error for "enough confirmations but someone objects" (5807); policies of up to 16 verifiers; refusal of malformed recipes; a tally that follows an external reference when its owner changes it; a statement past its lifetime that still counts. |
| Simulated in the demo | Independence. Both verifiers run on the one machine. Independent verifiers are different people's machines; nothing here makes two accounts independent. |
| Not done | A recipe with its own build command (`bldarg`) is stored but the tool will not rebuild it: it replays `stellar contract build` only. `.zip` archives. Any web page. Mainnet. A public download link (`source_uri`) in this deployment's recipes: the archive is `git archive` of the commit above. |
| Not tested | Rebuilding on an ARM machine (the image is pinned to its linux/amd64 build), on macOS, or with rootless Docker or Podman. Every rebuild so far ran on one of two x86-64 Linux machines, as uid 1000, 1001 or 0. |

## What a confirmation means

A confirmation says: this verifier ran the recipe's build, in the recipe's image, on the archive with the recipe's hash, and got this wasm, byte for byte. It does not say the source is safe, that the image is honest, or that the verifier is. Read the source; choose verifiers you have reason to believe; prefer several.

The guard fails closed. A missing or retracted statement counts as silence, and silence never passes. A mismatch about some other recipe for the same wasm is also silence about this one, not an objection.

Statements do not lapse. Each is written for the longest the network allows (about 180 days) and anyone can call `renew` to extend it. After that the entry is archived, not erased: a transaction that reads it has to pay to restore it, and then reads what it said ([CAP-66](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0066.md)). So an objection cannot be waited out, and a verifier who no longer stands by a confirmation has to retract it.

Callers pay for their own entries and nothing else. The registry does not extend its own lifetime at its callers' expense; whoever depends on it keeps it alive with `stellar contract extend`, as with any contract. The demo's last step does exactly that. On testnet, keeping the registry's code (15,827 bytes) alive for the longest the network allows cost 135.97 XLM on 2026-12-17, and its instance 0.13 XLM (transactions `a6e77d10bb9467820c4b47893b0ffa20537f35fb1d40ef2ddd5aac66b6dfc9cf` and `5de2d172b39fd3a7f529d6220d6fb2c1c4d804f91f8c899f3779b4a7532d5900`). The day before, the same code had cost 111.90 XLM (`b95a2694db6e26cd58c653fd1e0e2b30dbc1aad341e408804c88f5c1c6f4d2a7`): the price follows how full the network's storage is. That is the registry's real running cost, and nobody is assigned to pay it: this deployment lives until about June 2027 and then needs someone who cares.

The guard judges only the upgrades that go through it. A contract deployed from an external reference (Protocol 28, [CAP-85](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0085.md)) gets new code whenever the reference's owner changes one ledger entry; the contract is not called, so a guard inside it never runs. Deploy a guarded contract from a wasm hash, as the demo does, and give it no other function that changes its code. You can see which kind a contract is: this prints `{"wasm":"6e1f..."}` for the vault above, and something else for a contract run by reference (it needs `jq`).

```sh
stellar ledger entry fetch contract-data --contract CDYEOIZONADKQE5FBITEMVIUCSRGRWDYLW4VJQYFMVGMCIGZ2H2CA3CV --instance --network testnet | jq -c '.. | .executable? // empty'
```

Asking about such a contract from outside works: `tally_contract` follows the reference and answers for the wasm the contract runs at that moment.

## A rebuild is not automatically a build from source

`./scripts/prove-cache-refusal.sh` shows this on your machine in three to six minutes. An author builds altered code once, puts the innocent source file back, and publishes an archive that also contains the build directory. A verifier who unpacks that archive and replays the recorded command, exactly as SEP-58's appendix A shows, gets the altered code back: cargo finds its own bookkeeping, compiles none of the project's crates, and the "reproduced" wasm is byte for byte the one from the altered source. Measured here with cargo 1.100.1 in `stellar/stellar-cli:30.0.1`.

The tool asks the image's own cargo where the build will write (`cargo metadata`) and refuses an archive that already contains that directory. Checking for wasm files that were present before the build is not enough: the script's second half leaves the finished wasm out of the archive, the wasm then appears during the build, and it is still the altered code.

The tool also checks the archive's hash before unpacking, refuses entries that would be written outside the unpack directory or through a link, never follows links, accepts images only from repositories the verifier names (by default `docker.io/stellar/stellar-cli`), and pins the image's own Rust toolchain. The build still runs code from the archive inside a container. A container is not a wall; run verifiers on machines you can throw away.

## Cost

Worst case, by simulation on testnet on 2026-12-16 (`./scripts/measure.sh`). Percentages are of the network's per-transaction limit.

| call | instructions | ledger entries | bytes written | resource fee (XLM) |
|---|---|---|---|---|
| propose, the largest recipe the registry stores | 9,441,442 (2.4%) | 3 (0.8%) | 13,748 (10.4%) | 16.5267 |
| propose, a typical recipe | 754,570 (0.2%) | 3 (0.8%) | 428 (0.3%) | 0.5154 |
| attest, a verifier's first statement about a wasm | 691,999 (0.2%) | 4 (1.0%) | 316 (0.2%) | 0.3809 |
| attest, replacing a statement | 712,559 (0.2%) | 4 (1.0%) | 316 (0.2%) | 0.0011 |
| tally, 16 verifiers named, all with statements | 2,517,655 (0.6%) | 18 (4.5%) | 0 | 0.0015 |
| vault upgrade through the guard, policy of 16 of 16 | 3,113,752 (0.8%) | 21 (5.2%) | 1,100 (0.8%) | 0.0016 |

Most of a first statement's fee is rent for keeping it on the ledger for 180 days. The fee column moves a little from run to run, because rent depends on how full the network's storage is.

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

- Hosted services that rebuild and keep results off the ledger: [soroverify-verifier](https://github.com/soroverify/soroverify-verifier) (signs each verifier's result, so a record can be checked without trusting its database), [57blocks/soroban-verification-service](https://github.com/57blocks/soroban-verification-service) (aggregates across a list of trusted verifiers through an API), [bleu/scf-contract-source-verification](https://github.com/bleu/scf-contract-source-verification), [soroban-source-verify](https://github.com/fastaitop/soroban-source-verify) (rebuilds, with a mode that asks several verifiers), [SourceProof](https://github.com/shilpachittara/SourceProof), [stellar-scan-verify](https://github.com/coredevdave-cmd/stellar-scan-verify), [walnuthq/stellar-source-code-verification](https://github.com/walnuthq/stellar-source-code-verification) (runs the `stellar contract verify` command that was proposed for the CLI and serves the result over the registry API), and StellarExpert's validation. Any of them could write its results into this registry.
- SDF's experimental [verify plugin](https://github.com/stellar-experimental/stellar-contract-verify-plugin) rebuilds locally; [contract-verifications](https://github.com/stellar-experimental/contract-verifications) keeps daily results as files in a repository.
- Two draft SEPs, both opened on 2026-10-13 and still open pull requests on 2026-12-21. [Contract Verification Results](https://github.com/orgs/stellar/discussions/2037) ([PR 2038](https://github.com/stellar/stellar-protocol/pull/2038)) standardises what a verifier publishes: a JSON document per wasm with a verdict (`verified`, `mismatched` or `unverified`) and the SEP-58 recipe behind it, served over read-only HTTP. Its thread says this "does not rule out an on-chain registry". [Contract Verification Aggregation](https://github.com/orgs/stellar/discussions/2039) ([PR 2040](https://github.com/stellar/stellar-protocol/pull/2040)) has an aggregator that relays every verifier's answer without adjudicating, over a list of trusted verifiers its operator publishes. A statement here maps onto the first draft's verdicts: "reproduced" is `verified`, "a different wasm" is `mismatched`, and silence is `unverified`. Like the second draft, the registry counts and does not decide. Both drafts are read over HTTP, so neither gives a contract something it can check during its own upgrade, which is the part this project adds.
- On the ledger: [soroban-verify](https://github.com/eogenyi23-creator/soroban-verify) records a claim about where a wasm came from, under an admin who can revoke it, and does not rebuild. [REPORT-CARD](https://github.com/Hovibby/REPORT-CARD) folds audit attestations, static analysis and a source check into one A-to-F grade that a contract can read; auditors are admitted by a council.
- Several tools are called an upgrade guard: [soroban-upgrade-guard](https://github.com/devOgazi/soroban-upgrade-guard), [stellar-upgrade-guard](https://github.com/dfbustosus/stellar-upgrade-guard) and [UpgradeGuard](https://github.com/UpgradeGuardd/UpgradeGuard) compare the old and new wasm's interface or storage layout before an upgrade, off the ledger; [Soroban-guard](https://github.com/SoroForge/Soroban-guard) puts a delay and a council's approval in front of one. They ask whether the new code is compatible, or who agreed to it. None asks whether it was built from its source, and they would work alongside this.
- soroverify's README names a project called SoroSeal as offering "on-chain certification" at deploy time. I could not find its code or site, so I cannot compare.
- "Stellar Registry" is a registry of published packages. This project's registry contract is a different thing with an unluckily similar name.

Why there is no "verified" badge to paste into a page: a badge that was true last week is the problem described at the top. `stellar countersign status` asks the ledger each time.

How this list was made, on 2026-12-16 and 17. GitHub CLI: `gh search repos "sep-58"`, `gh search repos soroban "source verification"`, `gh search repos soroban "reproducible build" registry`, `gh search repos stellar contract "verified source"`, `gh search repos soroseal`, `gh search repos soroban attestation registry wasm`, `gh search repos soroban upgrade guard`, `gh search code "bldimg" "source_sha256"`, `gh search code "tally_contract" soroban`, `gh search code "verify_source" soroban`, `gh search code "update_current_contract_wasm" "reproduc"`. Web search: "SoroSeal Soroban deterministic builds on-chain certification contract verification Stellar" and "Soroban contract refuse upgrade unless wasm source verified on-chain registry verifiers attest reproducible build". Then the README of each project named above, the proposal's architecture document, and the four code-search hits whose file names suggested a gate on upgrades (they describe checks in CI and in deploy scripts, multi-signature approvals, and a pinned code hash; the other hits were not read). None of what was read has a contract refuse an upgrade on verifiers' rebuild results. A search finds what is public and indexed; it cannot show that nobody has built this.

## Claims, and what shows each one

| Claim | Shown by | Judging line |
|---|---|---|
| A contract refuses an upgrade until its named verifiers reproduced the wasm, then accepts it | `./scripts/demo.sh` steps 5 and 6; on testnet above; `cargo test -p countersign-guard` (25 tests, one a 300-case property) | Working product, Innovation |
| A wasm that records an honest recipe but was built from altered source is caught, and the objections are on the ledger | `./scripts/demo.sh` step 5; the second `tally` call above | Working product |
| The tally is what counting by hand gives, whatever the order of the verifiers | `cargo test -p countersign-registry tally` (property test against a slow model) | Code quality |
| The recipe id the tool computes offline is the id the contract computes | `fixtures/recipe_ids.json`, read by a test on each side | Code quality |
| The field formats are exactly SEP-58's | `cargo test -p sep58` (six properties, 4,000 cases each, against the SEP's own regular expressions) | Code quality |
| A naive rebuild can be fooled by an archive that carries a build directory, with or without the finished wasm in it; the tool refuses both | `./scripts/prove-cache-refusal.sh` | Innovation, Code quality |
| Every call stays under 11% of any network limit at its worst | `./scripts/measure.sh` | Working product |
| The same recipe gives the same bytes on another machine, whoever runs it | `./scripts/verify-deployed.sh` on yours: it rebuilds what the CI machine built. CI runs it too, as uid 1001. | Working product |
| The demo runs on a clean machine | The CI job `demo`, on every push | Working product |
| People want this | The quotes at the top are requests and measurements, not users. **Unproven** until someone in that discussion answers. | Market fit |

## The event's rules

| Rule (quoted from the event page, read 2026-12-16) | Where it is met |
|---|---|
| "A public GitHub, GitLab or Bitbucket repository with your full source code and a clear README: what it does, who it is for, and how to run it. If something is unfinished or mocked, say so." | This file; "Status" |
| "Testnet or mainnet, your choice. Include your contract IDs or a few transaction hashes so judges can verify it." | "On testnet" |
| "put your setup steps, any environment variables (no secrets) and the one command that starts your demo in a 'How to run' section of your README or an AGENTS.md file" | "How to run"; `AGENTS.md` |
| "Only work done during the submission period is scored." | `git log --format='%ad %s' --date=iso-strict`: every commit is dated 2026-12-16 or later |
| "Your submission must be your own original work, or use third-party code, assets and services you have the right to use under their licenses." | The code in this repository was written for this event. Its 279 third-party packages are Rust crates, every one offered under a permissive licence (MIT, Apache-2.0, BSD or Zlib; one adds Unicode-3.0 for its data tables): `cargo metadata --format-version 1 --locked \| jq -r '.packages[].license' \| sort \| uniq -c`. The regular expressions in the `sep58` tests are quoted from SEP-58. |
| "It must not [...] expose secrets or private keys" | No key is ever written into the repository; the scripts generate throwaway testnet keys in a temporary directory. `git grep -nE 'S[A-Z2-7]{55}'` finds nothing. |
| "hidden or misleading content meant to influence how a submission is evaluated, fake or borrowed on-chain evidence, and using several accounts" | Nothing hidden. Every on-chain reference above comes from the demo script, which you can run. `scripts/measure.sh` creates statements that no rebuild stands behind, on an instance of its own, and says so; that instance is not cited as evidence. |

## Licence

Apache-2.0. See `LICENSE`.
