# What a confirmation means, and what it does not

A confirmation says: this verifier ran the recipe's build, in the recipe's image, on the archive with the recipe's hash, and got this wasm, byte for byte. It does not say the source is safe, that the image is honest, or that the verifier is. Read the source; choose verifiers you have reason to believe; prefer several.

The guard fails closed. A missing or retracted statement counts as silence, and silence never passes. A mismatch about some other recipe for the same wasm is also silence about this one, not an objection.

Statements do not lapse. Each is written for the longest the network allows (about 180 days) and anyone can call `renew` to extend it. After that the entry is archived, not erased: a transaction that reads it has to pay to restore it, and then reads what it said ([CAP-66](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0066.md)). So an objection cannot be waited out, and a verifier who no longer stands by a confirmation has to retract it.

The guard asks whether code was reproduced, not whether it is newer. A contract can go back to an older version its verifiers reproduced. If a version turns out to be harmful, a verifier who retracts its statement about it closes that way back.

Callers pay for their own entries and nothing else. The registry does not extend its own lifetime at its callers' expense; whoever depends on it keeps it alive with `stellar contract extend`, as with any contract. The demo's step 6 does exactly that. On testnet, keeping the registry's code (16,391 bytes) alive for the longest the network allows cost 266.99 XLM on 2026-12-22, and its instance 0.25 XLM (transactions `ef771c4e61c4ef8710f2cc7ce9f29fee7991a3f6c8a634d0f1c842481a9dd773` and `73cd50f490ceb50cde12adeedc5cc550f676e1cc04a0df439f63563acaab6971`). Five days earlier a slightly smaller registry had cost 135.97 XLM: the price follows how full the network's storage is. That is the registry's real running cost, and nobody is assigned to pay it: this deployment lives until about June 2027 and then needs someone who cares.

A policy with a notice period can be replaced, after that period, by whoever the contract allows to announce another. An announcement does not run out: once its notice has passed it can take effect at any moment until it is cancelled. The page and `stellar countersign status` show it. A policy without a notice period can never be replaced; if its verifiers disappear, the contract keeps its code for good.

The guard judges only the upgrades that go through it. A contract deployed from an external reference (Protocol 28, [CAP-85](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0085.md)) gets new code whenever the reference's owner changes one ledger entry; the contract is not called, so a guard inside it never runs. Deploy a guarded contract from a wasm hash, as the demo does, and give it no other function that changes its code. You can see which kind a contract is: this prints `{"wasm":"aa66..."}` for the example vault, and something else for a contract run by reference (it needs `jq`).

```sh
stellar ledger entry fetch contract-data --contract CCSATPYMBKJKMBIEHUSPJBNIHXH2V3V3RM4MJIXLHHQ3A6EJ4AAKG56D --instance --network testnet | jq -c '.. | .executable? // empty'
```

Asking about such a contract from outside works: `tally_contract` follows the reference and answers for the wasm the contract runs at that moment.
