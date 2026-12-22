# An OpenZeppelin token with the guard

A fungible token made with [OpenZeppelin's Stellar contracts](https://github.com/OpenZeppelin/stellar-contracts). Their `Upgradeable` trait says *who* may upgrade. The guard adds *what* they may install:

```rust
#[only_role(operator, "manager")]
fn upgrade(e: &Env, new_wasm_hash: BytesN<32>, operator: Address) {
    countersign_guard::require_verified_wasm(e, &new_wasm_hash);   // the added line
    upgradeable::upgrade(e, &new_wasm_hash);
}
```

`cargo test` in this directory runs it against the real registry contract.

OpenZeppelin's crates are pinned to a commit of their main branch, because their last release on crates.io (0.8.0) is built for soroban-sdk 28 and this project uses 30.
