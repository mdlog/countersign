# Working on this repository

## How to run

```sh
./scripts/demo.sh
```

The whole flow on Stellar testnet with throwaway accounts: build in the pinned image, deploy, two verifiers rebuild and record, an impostor upgrade is refused, the honest upgrade is accepted, the vault's verifiers change after a notice period, and both contracts are paid for until about 180 days out. Needs `cargo`, `stellar` (CLI 30.0.1), `docker`, `git`, `curl` on Linux x86-64. About nine minutes. No environment variables are required; `STELLAR_NETWORK` defaults to `testnet`. The script prints the contract ids and transaction hashes it produced.

In half a minute, against what is already deployed, with only the Stellar CLI: `./scripts/quick-check.sh`. The page: https://mdlog.github.io/countersign/, or `cd web && npm ci && npm start`, then http://localhost:4173.

## Before committing

```sh
./scripts/check.sh
```

Formatting, clippy with warnings as errors, and every test that needs neither Docker nor a network, including the vault with its `v2` feature and the OpenZeppelin example. Commit only when it prints `check: all green`. For changes under `web/`: `npm test && npm run build` there. For changes to how the tool runs containers: `cargo test -p stellar-countersign --test sandbox -- --ignored`.

## Layout

- `crates/sep58`: SEP-58 field formats. `no_std`, no dependencies.
- `contracts/interface`: the registry's types, errors and client. Other contracts depend on this, not on the registry.
- `contracts/registry`: recipes, statements, tallies.
- `contracts/guard`: library that checks a policy against the registry before an upgrade.
- `contracts/vault`: example contract using the guard. Feature `v2` builds the next version.
- `cli`: the `stellar-countersign` plugin. `src/lib.rs` and its modules are what can be tested without a network or Docker (`recipe`, `meta`, `image`, `source`, `replay`, `policy`, `events`, `watching`). The rest belongs to the program: `main` (commands), `verify` (one check), `watch` (a verifier that acts on its own), `registry` (calls to the contract), `chain` (the `stellar` command), `sandbox` (containers).
- `web`: the page. `src/ledger.ts` asks the RPC server, `src/wasm.ts` reads wasm, `src/words.ts` turns answers into sentences, `src/view.ts` and `src/main.ts` draw. The first three have tests.
- `examples/openzeppelin`: a workspace of its own, so that its dependencies stay out of the main lock file.
- `action.yml`: the verifier as a GitHub Action.
- `deployment.json`: the testnet deployment that the page, `quick-check.sh` and `verify-deployed.sh` use. `demo.sh` writes a new one.
- `docs`: what does not fit in the README.
- `fixtures`: small wasm files and shared test vectors. `fixtures/rebuild.sh` regenerates the wasm files.
- `scripts`: `demo.sh`, `quick-check.sh`, `check.sh`, `verify-deployed.sh`, `prove-cache-refusal.sh`, `measure.sh`, `survey.py`.

## Rules of the code

- Tests come first and must be seen to fail before the code that satisfies them is written.
- The registry has no owner and no upgrade function. Do not add either.
- A call pays for the entries it writes and never for a contract's own code or instance. Tests in the registry and the vault hold this.
- The tool never handles a key. Everything on the network goes through the `stellar` command.
- Anything read from a wasm, a source archive or an event is hostile input. In the page it only ever becomes text, never markup.
- A verifier that acts on its own must not say anything a stranger could use against honest code. `cli/src/watching.rs` holds those rules.
- A guarded contract's policy changes only after notice. `set_policy` belongs in a constructor.
- Pinned versions: soroban-sdk 30.0.0, Stellar CLI 30.0.1, Rust 1.92.0 for the workspace. Contracts for deployment are built by `stellar countersign build` in `docker.io/stellar/stellar-cli:30.0.1` at the digest written in `scripts/demo.sh`, never on the host.
- The recipe id is the SHA-256 of the recipe's XDR encoding. `fixtures/recipe_ids.json` holds ids computed by the deployed contract; a test in the registry and a test in the tool both read it.
