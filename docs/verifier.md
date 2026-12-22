# Being a verifier

A verifier is an account and a machine with Docker. You choose whose code you check; contracts choose whether to count you.

```sh
cargo install --locked --path cli          # adds `stellar countersign`
stellar countersign watch --network testnet \
  --registry CONTRACT_ID \
  --contract CONTRACT_ID \
  --author ADDRESS \
  --source-account me
```

- `--contract` (repeatable): whatever code this contract runs is rebuilt from the recipe it records, now and after every upgrade.
- `--author` (repeatable): when this account asks for a check with `stellar countersign request`, the check is made.
- `--source-dir`: a directory with source archives named by their SHA-256, for recipes without a public link.
- `--once`: look once and stop, for a scheduled job. It exits with 2 if anything could not be read or checked.
- `--look-back`: how many ledgers back to look for requests when it starts. RPC servers keep about a week; if you ask for more, the watcher says from which ledger on it could look.

There is no database. What has been checked is what the registry has your statement about, so you can stop a watcher, move it, or run two.

## On GitHub Actions

This repository is also an action. In a repository of your own, with the secret key of an account made for this purpose in the secret `VERIFIER_KEY`:

```yaml
on:
  schedule:
    - cron: "17 */6 * * *"
  workflow_dispatch:
permissions: {}
jobs:
  verify:
    runs-on: ubuntu-24.04
    steps:
      - uses: mdlog/countersign@COMMIT
        with:
          registry: CONTRACT_ID
          contracts: CONTRACT_ID
          authors: ADDRESS
          secret-key: ${{ secrets.VERIFIER_KEY }}
```

For mainnet, add `network: mainnet` and the `rpc-url` of a server you use; the Stellar CLI has none of its own for it.

It has not been run on GitHub yet; the steps it is made of have (the Stellar CLI from the image, the tool, `watch --once`).

## What a stranger can and cannot make you do

- Nothing, unless you named them with `--author` or passed `--any-author`. With the latter, anyone can have your machine build what they like.
- An event in the registry with odd values in it is skipped before any of it reaches a command.
- They cannot make you take back a confirmation. Code you have reproduced is never put in question again by another recipe.
- They cannot make you object to somebody else's code. A mismatch goes on record only if the recipe is the one the code itself claims to come from. Otherwise anyone could propose a wrong recipe for honest code and have you block its upgrade.
- If a build cannot be run, because a download failed for example, nothing is recorded. The watcher tries again, waiting twice as long after each failure and at most six hours. A contract or a query that cannot be read is reported and does not hold up the others.
- They cannot bury a request of an author you follow under a thousand of their own: the watcher asks the server for that author's alone, and reads every page of the answer.

What the build itself could do to your machine is in [rebuilding.md](rebuilding.md).
