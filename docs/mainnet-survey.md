# How many contracts on mainnet let you check their code

```sh
python3 scripts/survey.py     # about ten seconds; needs git and python3
```

The data is [stellar-experimental/contract-wasms](https://github.com/stellar-experimental/contract-wasms), which downloads the code of mainnet's contracts every day. The script reads the state of 22 December 2026 (commit `c45ca08c`). For each wasm it looks at three things: which host functions it imports, which metadata it records, and which contracts have been seen running it.

| | |
|---|---:|
| Different wasm files | 6,523 |
| that import a function which replaces a contract's own code | 3,300 |
| that record a full SEP-58 recipe (`bldimg` and `source_sha256`) | 34 |
| of those, with a public link to the source archive | 3 |
| Contracts seen | 175,863 |
| that have run a wasm able to replace itself | 159,329 |
| **seen running more than one wasm: their code was changed** | **1,863** |
| **of those, that ever ran a wasm with a full recipe** | **1** |

What this does not say:

- The contracts seen are, in that repository's words, "a best guess from daily downloads, and is not derived from tracking every ledger". A contract upgraded twice between two downloads, or before the downloads began, is missed. So 1,863 is a lower bound.
- A contract without a recipe is not a bad contract. SEP-58 is a draft, and tools began to write these fields only this year. Its source may well be public, and someone may have checked it by other means. What is missing is a way to check that starts from the ledger.
- Importing the function does not mean that anyone can call it. Most contracts in the count of 159,329 are copies of a few wasm files, such as wallets.
