//! A token made with OpenZeppelin's Stellar contracts, whose code can only be
//! replaced by code its verifiers have rebuilt from source.
//!
//! OpenZeppelin's `Upgradeable` leaves it to the contract to decide who may
//! upgrade. Here that is whoever has the `manager` role, as in their own
//! examples. The guard adds the other half, *what* they may install, with one
//! line: [`countersign_guard::require_verified_wasm`].
#![no_std]

use countersign_guard::{PendingPolicy, Policy};
use soroban_sdk::{
    contract, contractimpl, symbol_short, Address, BytesN, Env, MuxedAddress, String, Symbol, Vec,
};
use stellar_access::access_control::{self, AccessControl};
use stellar_contract_utils::upgradeable::{self, Upgradeable};
use stellar_macros::{only_admin, only_role};
use stellar_tokens::fungible::{Base, FungibleToken};

#[contract]
pub struct Token;

#[contractimpl]
impl Token {
    pub fn __constructor(e: &Env, admin: Address, manager: Address, supply: i128, policy: Policy) {
        access_control::set_admin(e, &admin);
        access_control::grant_role_no_auth(e, &manager, &symbol_short!("manager"), &admin);
        countersign_guard::set_policy(e, &policy);
        Base::set_metadata(
            e,
            7,
            String::from_str(e, "Example"),
            String::from_str(e, "EXMPL"),
        );
        Base::mint(e, &admin, supply);
    }

    pub fn policy(e: &Env) -> Policy {
        countersign_guard::policy(e)
    }

    pub fn pending_policy(e: &Env) -> Option<PendingPolicy> {
        countersign_guard::pending_policy(e)
    }

    #[only_admin]
    pub fn announce_policy(e: &Env, policy: Policy) -> u64 {
        countersign_guard::announce_policy(e, &policy)
    }

    #[only_admin]
    pub fn adopt_policy(e: &Env) {
        countersign_guard::adopt_policy(e);
    }

    #[only_admin]
    pub fn cancel_policy(e: &Env) {
        countersign_guard::cancel_policy(e);
    }
}

#[contractimpl]
impl Upgradeable for Token {
    #[only_role(operator, "manager")]
    fn upgrade(e: &Env, new_wasm_hash: BytesN<32>, operator: Address) {
        countersign_guard::require_verified_wasm(e, &new_wasm_hash);
        upgradeable::upgrade(e, &new_wasm_hash);
    }
}

#[contractimpl(contracttrait)]
impl FungibleToken for Token {
    type ContractType = Base;
}

#[contractimpl(contracttrait)]
impl AccessControl for Token {}

#[cfg(test)]
mod test;
