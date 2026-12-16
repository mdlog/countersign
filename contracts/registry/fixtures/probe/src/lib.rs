#![no_std]
use soroban_sdk::{contract, contractimpl, BytesN, Env};

#[contract]
pub struct Probe;

#[contractimpl]
impl Probe {
    pub fn version(_env: Env) -> u32 {
        if cfg!(feature = "v2") {
            2
        } else {
            1
        }
    }

    /// Replace this contract's code. No checks: this is a test fixture.
    pub fn upgrade(env: Env, new_wasm_hash: BytesN<32>) {
        env.deployer()
            .update_current_contract(soroban_sdk::ContractExecutable::Wasm(new_wasm_hash));
    }
}
