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
- `--once`: look once and stop, for a scheduled job.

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

It has not been run on GitHub yet; the steps it is made of have (the Stellar CLI from the image, the tool, `watch --once`).

## What a stranger can and cannot make you do

- Nothing, unless you named them with `--author` or passed `--any-author`. With the latter, anyone can have your machine build what they like.
- An event in the registry with odd values in it is skipped before any of it reaches a command.
- They cannot make you take back a confirmation. Code you have reproduced is never put in question again by another recipe.
- They cannot make you object to somebody else's code. A mismatch goes on record only if the recipe is the one the code itself claims to come from. Otherwise anyone could propose a wrong recipe for honest code and have you block its upgrade.
- If a build cannot be run, because a download failed for example, nothing is recorded. After three failures the watcher leaves that code alone until it is started again.

What the build itself could do to your machine is in [rebuilding.md](rebuilding.md).
