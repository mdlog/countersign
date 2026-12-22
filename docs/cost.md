# What the calls cost

The worst case, by simulation on testnet on 2026-12-22: `./scripts/measure.sh`, about two minutes. Sixteen verifiers is the most a policy can name, and every one of them has a statement on record. Percentages are of the network's limit for one transaction.

| call | instructions | ledger entries | bytes read | bytes written | resource fee (XLM) |
|---|---|---|---|---|---|
| propose, the largest recipe the registry stores | 9,444,103 (2.4%) | 3 (0.8%) | 0 (0.0%) | 13,748 (10.4%) | 38.7993 |
| propose, a typical recipe | 757,129 (0.2%) | 3 (0.8%) | 0 (0.0%) | 428 (0.3%) | 1.2088 |
| attest, a verifier's first statement about a wasm | 694,558 (0.2%) | 4 (1.0%) | 0 (0.0%) | 316 (0.2%) | 0.8928 |
| request, asking verifiers for a rebuild | 570,659 (0.1%) | 3 (0.8%) | 0 (0.0%) | 0 (0.0%) | 0.0008 |
| attest, replacing a statement | 713,752 (0.2%) | 4 (1.0%) | 0 (0.0%) | 316 (0.2%) | 0.0010 |
| tally, 1 verifier named | 604,885 (0.2%) | 3 (0.8%) | 0 (0.0%) | 0 (0.0%) | 0.0007 |
| tally, 16 verifiers named, all with statements | 2,531,753 (0.6%) | 18 (4.5%) | 0 (0.0%) | 0 (0.0%) | 0.0015 |
| tally_contract, 16 verifiers named | 2,024,204 (0.5%) | 19 (4.8%) | 0 (0.0%) | 0 (0.0%) | 0.0015 |
| announce another policy of 16 verifiers | 1,241,981 (0.3%) | 2 (0.5%) | 0 (0.0%) | 2,064 (1.6%) | 0.1042 |
| vault upgrade through the guard, policy of 16 of 16 | 3,186,040 (0.8%) | 21 (5.2%) | 0 (0.0%) | 1,128 (0.9%) | 0.0016 |

Most of the fee of a first statement, and of a new recipe, is rent for keeping it on the ledger for the longest the network allows, about 180 days. Rent follows how full the network's storage is, so the fees move from day to day. Keeping the registry's own code alive is a separate cost, described in [what a confirmation means](what-a-confirmation-means.md).

The script deploys a registry of its own and fills it with statements that no rebuild stands behind, because only their number matters here. Nothing else in this repository refers to that registry.
