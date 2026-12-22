//! Example: a token vault whose code can only be replaced by code that the
//! vault's chosen verifiers have reproduced from source.
//!
//! The vault holds one token for many depositors. Its admin can upgrade it,
//! which on most contracts means the admin can replace the code with
//! anything. Here the upgrade goes through `countersign_guard`, so the admin
//! can only move the vault to code that the vault's verifiers have rebuilt from
//! source, byte for byte. The admin can replace the verifiers, but has to
//! announce it on the ledger first and wait out the notice period the vault was
//! created with, while depositors can still leave.
#![no_std]

use countersign_guard::{PendingPolicy, Policy};
use soroban_sdk::token::TokenClient;
use soroban_sdk::{contract, contracterror, contractimpl, contracttype, Address, BytesN, Env};

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod test;

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Token,
    Balance(Address),
}

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    /// The amount is zero or negative.
    InvalidAmount = 1,
    /// The withdrawal is larger than the depositor's balance.
    InsufficientBalance = 2,
}

#[contract]
pub struct Vault;

fn admin(env: &Env) -> Address {
    env.storage().instance().get(&DataKey::Admin).unwrap()
}

fn token(env: &Env) -> TokenClient<'_> {
    let address: Address = env.storage().instance().get(&DataKey::Token).unwrap();
    TokenClient::new(env, &address)
}

/// Store a depositor's balance and keep it alive for as long as the network
/// allows. The vault's own lifetime is its operator's to pay for, not the
/// depositor's.
fn store_balance(env: &Env, depositor: Address, balance: i128) {
    let longest = env.storage().max_ttl();
    let key = DataKey::Balance(depositor);
    env.storage().persistent().set(&key, &balance);
    env.storage()
        .persistent()
        .extend_ttl(&key, longest, longest);
}

#[contractimpl]
impl Vault {
    /// `policy` says who the vault trusts to rebuild its code. With a notice
    /// period of `None` that is final; otherwise the admin can replace it, see
    /// [`Vault::announce_policy`].
    pub fn __constructor(env: Env, admin: Address, token: Address, policy: Policy) {
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Token, &token);
        countersign_guard::set_policy(&env, &policy);
    }

    /// Move `amount` of the token from `from` into the vault. Returns the
    /// depositor's new balance.
    pub fn deposit(env: Env, from: Address, amount: i128) -> Result<i128, Error> {
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        from.require_auth();

        token(&env).transfer(&from, env.current_contract_address(), &amount);
        let balance = Self::balance(env.clone(), from.clone()) + amount;
        store_balance(&env, from, balance);
        Ok(balance)
    }

    /// Move `amount` of the token from the vault back to `to`, out of `to`'s
    /// own balance. Returns the depositor's new balance.
    pub fn withdraw(env: Env, to: Address, amount: i128) -> Result<i128, Error> {
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        to.require_auth();

        let balance = Self::balance(env.clone(), to.clone());
        if amount > balance {
            return Err(Error::InsufficientBalance);
        }
        let balance = balance - amount;
        store_balance(&env, to.clone(), balance);
        token(&env).transfer(&env.current_contract_address(), &to, &amount);
        Ok(balance)
    }

    pub fn balance(env: Env, of: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey::Balance(of))
            .unwrap_or(0)
    }

    pub fn version(_env: Env) -> u32 {
        if cfg!(feature = "v2") {
            2
        } else {
            1
        }
    }

    /// Who this vault trusts to rebuild its code, and how many must agree.
    pub fn policy(env: Env) -> Policy {
        countersign_guard::policy(&env)
    }

    /// Announce new verifiers, and return the ledger time from which the admin
    /// can put them in force. Until then nothing changes and depositors can
    /// withdraw.
    pub fn announce_policy(env: Env, policy: Policy) -> u64 {
        admin(&env).require_auth();
        countersign_guard::announce_policy(&env, &policy)
    }

    /// The announced policy and when it can take effect, if there is one.
    pub fn pending_policy(env: Env) -> Option<PendingPolicy> {
        countersign_guard::pending_policy(&env)
    }

    /// Put the announced policy in force, once its notice has passed.
    pub fn adopt_policy(env: Env) {
        admin(&env).require_auth();
        countersign_guard::adopt_policy(&env);
    }

    /// Take the announced policy back.
    pub fn cancel_policy(env: Env) {
        admin(&env).require_auth();
        countersign_guard::cancel_policy(&env);
    }

    /// Replace the vault's code. Only the admin may ask, and the guard only
    /// lets through code the policy's verifiers have reproduced.
    pub fn upgrade(env: Env, new_wasm_hash: BytesN<32>) {
        admin(&env).require_auth();
        countersign_guard::upgrade(&env, &new_wasm_hash);
    }
}
