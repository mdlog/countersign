# Working on this repository

## How to run

```sh
./scripts/demo.sh
```

The whole flow on Stellar testnet with throwaway accounts: build in the pinned image, deploy, two verifiers rebuild and record, an impostor upgrade is refused, the honest upgrade is accepted, and both contracts are paid for until about 180 days out. Needs `cargo`, `stellar` (CLI 30.0.1), `docker`, `git`, `curl` on Linux x86-64. Nine to thirteen minutes. No environment variables are required; `STELLAR_NETWORK` defaults to `testnet`. The script prints the contract ids and transaction hashes it produced.

## Before committing

```sh
./scripts/check.sh
```

Formatting, clippy with warnings as errors, and every test, including the vault with its `v2` feature. Commit only when it prints `check: all green`.

## Layout

- `crates/sep58`: SEP-58 field formats. `no_std`, no dependencies.
- `contracts/interface`: the registry's types, errors and client. Other contracts depend on this, not on the registry.
- `contracts/registry`: recipes, statements, tallies.
- `contracts/guard`: library that checks a policy against the registry before an upgrade.
- `contracts/vault`: example contract using the guard. Feature `v2` builds the next version.
- `cli`: the `stellar-countersign` plugin. `src/lib.rs` and its modules are everything that can be tested without a network or Docker; `src/main.rs` is the rest.
- `fixtures`: small wasm files and shared test vectors. `fixtures/rebuild.sh` regenerates the wasm files.
- `scripts`: `demo.sh`, `check.sh`, `verify-deployed.sh`, `prove-cache-refusal.sh`, `measure.sh`.

## Rules of the code

- Tests come first and must be seen to fail before the code that satisfies them is written.
- The registry has no owner and no upgrade function. Do not add either.
- A call pays for the entries it writes and never for a contract's own code or instance. Tests in the registry and the vault hold this.
- The tool never handles a key. Everything on the network goes through the `stellar` command.
- Anything read from a wasm or a source archive is hostile input.
- Pinned versions: soroban-sdk 30.0.0, Stellar CLI 30.0.1, Rust 1.92.0 for the workspace. Contracts for deployment are built by `stellar countersign build` in `docker.io/stellar/stellar-cli:30.0.1` at the digest written in `scripts/demo.sh`, never on the host.
- The recipe id is the SHA-256 of the recipe's XDR encoding. `fixtures/recipe_ids.json` holds ids computed by the deployed contract; a test in the registry and a test in the tool both read it.
