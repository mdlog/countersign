# Countersign

**A Stellar contract that refuses to run new code until people it trusts have rebuilt that code from source.**

**[Try it in the browser](https://mdlog.github.io/countersign/)**: press "Install the altered code" and watch the vault refuse.

**[Watch the demo](https://youtu.be/UfjTcJeWHHE)** (2 minutes, synthetic voice): the refusal, how it works, and what is missing.

[![The page showing the example vault: three verifiers have signed for its code](docs/page.png)](https://mdlog.github.io/countersign/)

Whoever controls an upgradeable contract can swap its code for anything. The people whose money is in it see a new hash and nothing else. Countersign lets the contract itself ask first: verifiers rebuild the new code from its source and record on the ledger whether they got the same bytes, and the contract will not upgrade unless enough of the verifiers it named did, and none got something else.

It is for teams that run a contract holding other people's money, and for the people who already rebuild contracts to check them, whose results no contract can read today. Nobody in either group uses it yet. It runs on testnet and has not been audited. Built for Stellar Hacks: Full Orbit, December 2026.

## See it in half a minute

Against the contracts already on testnet, with nothing sent and no account needed:

```sh
./scripts/quick-check.sh          # needs only the Stellar CLI
cd web && npm ci && npm start     # the same page from your own copy, at http://localhost:4173
```

The page asks the testnet to run the vault's real `upgrade` as its admin, with altered code, and shows the vault refusing. It also reads any other contract on testnet or mainnet.

## Why

On 22 December 2026 I counted what runs on mainnet, from [a public collection of its contract code](https://github.com/stellar-experimental/contract-wasms). **1,863 contracts have had their code changed. One of them has ever run code that records all that is needed to rebuild it.** ([How I counted](docs/mainnet-survey.md), and a script to do it again in ten seconds.)

[SEP-58](https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0058.md) (draft) gives a wasm a place to record how it was built. What happens after someone rebuilds it is left open, and today the answer lands in a service's database, where no contract can read it. From [SDF discussion 1945](https://github.com/orgs/stellar/discussions/1945):

- "Why do we not serve this information onchain instead? [...] Also if onchain that opens many possibilities with cross contract calls." (tupui, 2026-06-05)
- "20 of the 113 contracts I track as verified on StellarExpert have been upgraded to code that has no StellarExpert validation." (pabl0ramirez, 2026-10-11)

These are people asking for the thing and measuring the gap. They are not users.

## How it works

1. **The author** builds from a source archive in a pinned image. The wasm records the recipe. `stellar countersign request` asks for a check.
2. **Verifiers** run `stellar countersign watch`. It rebuilds the code in a container without network or privileges, compares bytes, and signs one of two statements into the registry: *reproduced*, or *I got this other wasm*.
3. **The contract** stores whom it trusts and how many must agree. Its `upgrade` goes through the guard, which asks the registry and refuses unless enough reproduced the code from one recipe and none got something else.
4. **The admin** can change the verifiers only by announcing the new ones on the ledger and waiting out a notice period, so that depositors can leave first. Or never, if the contract was set up that way.

The registry has no owner, no admin and no upgrade function. It never says that code "is verified". It counts the statements of the verifiers you name.

| Part | |
|---|---|
| `contracts/registry` | Recipes, statements, requests and tallies |
| `contracts/guard` | The library a contract calls before it upgrades |
| `contracts/vault` | Example: holds deposits, upgrades through the guard |
| `examples/openzeppelin` | Example: an OpenZeppelin token, guarded with one added line |
| `cli` | `stellar countersign`, a Stellar CLI plugin: `build`, `verify`, `request`, `watch`, `status` |
| `web` | The page. Static, reads only, no wallet, no server |
| `action.yml` | The verifier as a GitHub Action |

## Use it

**In a contract:**

```rust
pub fn __constructor(env: Env, admin: Address, policy: countersign_guard::Policy) {
    countersign_guard::set_policy(&env, &policy); // registry, verifiers, how many, notice period
    // ...
}

pub fn upgrade(env: Env, new_wasm_hash: BytesN<32>) {
    admin(&env).require_auth();
    countersign_guard::upgrade(&env, &new_wasm_hash); // panics unless its verifiers reproduced it
}
```

The guard's errors are 5801 to 5812; 5806 means too few have reproduced the code, 5807 that one of them objects. `require_verified_contract(&env, &other)` applies the same rule to a contract you are about to call. With OpenZeppelin's `Upgradeable` it is [one added line](examples/openzeppelin).

**As a verifier:** [docs/verifier.md](docs/verifier.md). **As anyone:** `stellar countersign status --network testnet --contract CONTRACT_ID` reads the contract's own policy and says what its verifiers say.

## How to run

The whole flow from a fresh clone, on testnet, with throwaway accounts:

```sh
./scripts/demo.sh
```

It needs `cargo` (through rustup, which picks up the pinned toolchain), a C linker, `stellar` (CLI 30.0.1), `docker`, `git` and `curl` on Linux x86-64, and takes about nine minutes, most of it compiling in containers. Your own Stellar identities are not touched. No environment variables are required; `STELLAR_NETWORK` defaults to `testnet`.

It builds the contracts and an impostor, which records the honest recipe but no longer asks a depositor to sign for a withdrawal. Two verifiers rebuild what is deployed. The vault refuses the impostor and the honest next version while nobody has looked, refuses both with one confirmation, and with two takes the honest one, deposit intact. Then the admin adds a third verifier and is held to the notice period.

<details>
<summary>If you do not have Stellar CLI 30.0.1</summary>

Take it out of the image the demo uses anyway (on a minimal Debian or Ubuntu it also needs the package `libdbus-1-3`):

```sh
id="$(docker create "$(grep -m1 '^IMAGE=' scripts/demo.sh | cut -d'"' -f2)")"
mkdir -p ~/.local/bin && docker cp "$id:/usr/local/bin/stellar" ~/.local/bin/stellar && docker rm "$id"
export PATH="$HOME/.local/bin:$PATH"
```

</details>

The other checks:

| Command | Time | |
|---|---|---|
| `./scripts/quick-check.sh` | half a minute | what the deployed contracts say and refuse |
| `./scripts/check.sh` | under a minute once compiled | format, lints as errors, 272 tests |
| `./scripts/verify-deployed.sh` | a minute | rebuilds the deployed contracts from this repository and compares bytes |
| `cargo test -p stellar-countersign --test sandbox -- --ignored` | seconds | what a hostile build can and cannot do (Docker) |
| `./scripts/prove-cache-refusal.sh` | 3 to 6 minutes | [fools a naive rebuild, and not this one](docs/rebuilding.md) |
| `./scripts/measure.sh` | a few minutes | [what each call costs](docs/cost.md) |
| `cd web && npm ci && npm test` | seconds | the page's 24 tests |

## On testnet

From a run of `./scripts/demo.sh` at commit `c4262c5` on 2026-12-22, on my own machine. The same data is in `deployment.json`, which the page and the scripts read.

| | |
|---|---|
| Registry | [`CBJ55DUDVFOQ6PKINOZNN6ZEIB4QXPZR4EGKJJ3CNH6Z36ZJURKSOAYM`](https://stellar.expert/explorer/testnet/contract/CBJ55DUDVFOQ6PKINOZNN6ZEIB4QXPZR4EGKJJ3CNH6Z36ZJURKSOAYM) |
| Vault, now running version 2 | [`CCSATPYMBKJKMBIEHUSPJBNIHXH2V3V3RM4MJIXLHHQ3A6EJ4AAKG56D`](https://stellar.expert/explorer/testnet/contract/CCSATPYMBKJKMBIEHUSPJBNIHXH2V3V3RM4MJIXLHHQ3A6EJ4AAKG56D) |
| Verifier A | [`GAPRFGVUT37242EJO5NG5Z2IMRZYOC7RBF3GPPPY2CMF2OQDVHVWHJYB`](https://stellar.expert/explorer/testnet/account/GAPRFGVUT37242EJO5NG5Z2IMRZYOC7RBF3GPPPY2CMF2OQDVHVWHJYB) |
| Verifier B | [`GCEU5PCXOHXIKVNP6E2ZQ7C6KR7FBK4HCGVE5UM5CGJNZL6QT7IOSCIP`](https://stellar.expert/explorer/testnet/account/GCEU5PCXOHXIKVNP6E2ZQ7C6KR7FBK4HCGVE5UM5CGJNZL6QT7IOSCIP) |
| Verifier C | [`GAC7C7Y3RQVNAQEYMTFFRUKQAUOC2BRGLPUBQ54KSMQP5FESUTVLDHCA`](https://stellar.expert/explorer/testnet/account/GAC7C7Y3RQVNAQEYMTFFRUKQAUOC2BRGLPUBQ54KSMQP5FESUTVLDHCA) |
| Version 2, accepted | wasm `aa668f605b2f2c0ba742257e496455f2ecb03e0f663d1a75c218d75d0d7c5e69` |
| The impostor, refused | wasm `38ef130ee7b2f7a652fd4229c4568abeb4bfd0edf34181c8b799f1978c4929f3` |
| The upgrade | transaction [`89d87f03ede6b589ac609b921df13d8b5ae952b2ef162c41d4b92089150521df`](https://stellar.expert/explorer/testnet/tx/89d87f03ede6b589ac609b921df13d8b5ae952b2ef162c41d4b92089150521df) |
| New verifiers announced, then adopted | transactions [`71e3afdc…`](https://stellar.expert/explorer/testnet/tx/71e3afdc35bf23729ea7efad42f693d14d760119ace3e7671ff5ddc8a4e0f2f9) and [`5b607997…`](https://stellar.expert/explorer/testnet/tx/5b607997ba9564c88150cc115a80f22e56f22ab1a018c98b205efbd719e12416) |

<details>
<summary>The eleven statements, as transactions</summary>

| Verifier | About | Said | Transaction |
|---|---|---|---|
| A | the registry | reproduced | [`80be3adf982c657a2f96a42ef80e0d83974369248f158e16286d1af720b08ab9`](https://stellar.expert/explorer/testnet/tx/80be3adf982c657a2f96a42ef80e0d83974369248f158e16286d1af720b08ab9) |
| A | the vault, first version | reproduced | [`455be91313612d2db8369f4a376ce99b36a1a556fb6758074b821bd3bfd23119`](https://stellar.expert/explorer/testnet/tx/455be91313612d2db8369f4a376ce99b36a1a556fb6758074b821bd3bfd23119) |
| A | the impostor | got a different wasm | [`548cbdf00dd8496f38ac693a5fc5123ee2571d95effeb29fa93a8f38e030d4a6`](https://stellar.expert/explorer/testnet/tx/548cbdf00dd8496f38ac693a5fc5123ee2571d95effeb29fa93a8f38e030d4a6) |
| A | the vault, version 2 | reproduced | [`242d9ca07ec7ec9250f23353d76deafee1566c3a1db08693ce2b9cc4fd94c166`](https://stellar.expert/explorer/testnet/tx/242d9ca07ec7ec9250f23353d76deafee1566c3a1db08693ce2b9cc4fd94c166) |
| B | the registry | reproduced | [`d03b6c01ae1d34c58637d95ce5a3d70fe01c124317a963082eb85c92ac06dbd8`](https://stellar.expert/explorer/testnet/tx/d03b6c01ae1d34c58637d95ce5a3d70fe01c124317a963082eb85c92ac06dbd8) |
| B | the vault, first version | reproduced | [`31adeb472439aeccded72ddb8c8e826319cc0abf9e438e9bbd4a6df578a05550`](https://stellar.expert/explorer/testnet/tx/31adeb472439aeccded72ddb8c8e826319cc0abf9e438e9bbd4a6df578a05550) |
| B | the impostor | got a different wasm | [`c8979d26cf6bfbab700b890ec13c52fcf80cf3a53125a92439915eb3ab0123e4`](https://stellar.expert/explorer/testnet/tx/c8979d26cf6bfbab700b890ec13c52fcf80cf3a53125a92439915eb3ab0123e4) |
| B | the vault, version 2 | reproduced | [`e73ae5207f7a3993f5067c0f45b9eae6989d9d5b9c4fd373dea21923326be935`](https://stellar.expert/explorer/testnet/tx/e73ae5207f7a3993f5067c0f45b9eae6989d9d5b9c4fd373dea21923326be935) |
| C | the registry | reproduced | [`3a809b37736a0edf7fa84361e7152d4ede300b9e0dd8fa2088f475aee0983f84`](https://stellar.expert/explorer/testnet/tx/3a809b37736a0edf7fa84361e7152d4ede300b9e0dd8fa2088f475aee0983f84) |
| C | the vault, version 2 | reproduced | [`3080408092a25afaa80f806fe01b378747d8f247209eaab8e241dcedec2b43a2`](https://stellar.expert/explorer/testnet/tx/3080408092a25afaa80f806fe01b378747d8f247209eaab8e241dcedec2b43a2) |
| C | the impostor | got a different wasm | [`d840792acdbd76e3a8a46db1d759f2bf7bacbe464ee2d1f936424d7776ad70cc`](https://stellar.expert/explorer/testnet/tx/d840792acdbd76e3a8a46db1d759f2bf7bacbe464ee2d1f936424d7776ad70cc) |

A and B are from the demo. C was added by its step 5, and made these three later, by way of the GitHub Action's steps run by hand. All three are mine.

</details>

A refused upgrade leaves no transaction: the network refuses it in simulation and nothing is submitted. What the ledger shows is that the vault never ran the impostor, and the two statements against it. `quick-check.sh` asks for the refusal again.

`./scripts/verify-deployed.sh` rebuilds both contracts from that commit on your machine and compares them with the ledger, byte for byte. If your git packs the commit differently, it stops at the archive's hash and says so. An earlier deployment was built [by this repository's CI](https://github.com/mdlog/countersign/actions/runs/50012277373) and rebuilt on my desktop, and one before that the other way round.

## What is finished and what is not

| | |
|---|---|
| Works, and the demo does it on testnet | Recipes, requests and statements; tallies for a wasm and for a live contract; the guard refusing and accepting; objections; changing verifiers after notice; `build`, `verify`, `request`, `watch --once`, `status`; the page |
| Works, covered by tests only | Retracting and renewing a statement; the separate error for "enough agree but one objects"; policies of up to 16 verifiers; a policy that can never change; the OpenZeppelin example |
| Simulated | Independence. All of the verifiers here run on one machine. Independent verifiers are different people's machines, and nothing here makes two accounts independent |
| Not done | An audit. Mainnet. A public download link in this deployment's recipes (the archive is `git archive` of the commit above). Recipes with a build command of their own, and `.zip` archives: the registry stores the former, and the tool rebuilds neither |
| Not tried | The GitHub Action on GitHub itself (its steps were run by hand). Rebuilding on ARM or macOS, or with rootless Docker or Podman |

A confirmation means that a verifier got the same bytes from that source. It does not mean the source is safe, or that the verifier is honest. [What it means, what it costs to keep, and where the guard does not reach](docs/what-a-confirmation-means.md).

## What is new here

Rebuilding contracts, and recording the results on a ledger, are not new ideas; several teams rebuild today and one has designed a registry. What I did not find anywhere is a contract that refuses its own upgrade over it. [The projects I looked at, and how I searched](docs/earlier-work.md).

## Claims, and what shows each one

| Claim | Shown by |
|---|---|
| A contract refuses an upgrade until its verifiers reproduced the code, then takes it | `quick-check.sh`; the page; `demo.sh` step 4; `cargo test -p countersign-guard` (37 tests, one a property over 300 cases) |
| Code that records an honest recipe but was built from altered source is caught, with the objections on the ledger | `quick-check.sh`; `demo.sh` step 4 |
| An admin cannot swap the verifiers without notice | `demo.sh` step 5; `cargo test -p countersign-guard` |
| What runs on testnet is this repository's code | `verify-deployed.sh` |
| A rebuild can be fooled by what is in the archive, and this tool is not | `prove-cache-refusal.sh`; the `sandbox` tests |
| Nothing from a source archive runs while the build has a network | the `sandbox` tests |
| A stranger cannot make a verifier object to honest code | `cargo test -p stellar-countersign --test ledger` |
| The tally is what counting by hand gives | `cargo test -p countersign-registry tally` (property test against a slow model) |
| Every call stays far below the network's limits | `measure.sh` |
| People want this | **Unproven.** The quotes above are requests and measurements, not users |

[The event's rules, and where each is met](docs/event-rules.md). Licence: Apache-2.0.
