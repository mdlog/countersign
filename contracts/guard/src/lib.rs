//! A guard for contracts that depend on code: their own next version, or
//! another contract they are about to call.
//!
//! A contract stores a [`Policy`] once: which registry to ask, which verifiers
//! it trusts, and how many of them must agree. After that it can require that
//! a wasm, or the wasm another contract is running right now, was reproduced
//! from source by that many of those verifiers with none of them objecting.
//!
//! "Verified" here means that the named verifiers had the source of the code
//! and that it builds to exactly these bytes. It does not mean the code is
//! safe, and it does not mean the source is public: a recipe may leave out
//! where the source can be downloaded.
//!
//! Verifiers can disappear, and one that turns hostile can object to
//! everything. So a policy may be replaced, but only in the open: the new one
//! is announced on the ledger and takes effect after the notice period the old
//! one sets. Until then the old policy is in force, and whoever dislikes the
//! new verifiers can leave. No amount of waiting lets unverified code through.
//!
//! Every function here panics with a [`GuardError`] when its requirement is
//! not met, so the calling transaction fails and nothing it did is kept.
#![no_std]

use countersign_interface::{Error as RegistryError, RegistryClient, Tally, MAX_VERIFIERS};
use soroban_sdk::{
    contracterror, contractevent, contracttype, panic_with_error, symbol_short, Address, BytesN,
    ContractExecutable, Env, Symbol, Vec,
};

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod test;

/// Who a contract trusts to rebuild code, and how many of them must agree.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Policy {
    /// How many seconds pass between announcing another policy and it taking
    /// effect. `None`: this policy can never be replaced by an announcement.
    pub notice: Option<u64>,
    /// The Countersign registry to ask.
    pub registry: Address,
    /// How many of `verifiers` must have reproduced the wasm from one recipe.
    pub threshold: u32,
    /// The verifiers whose statements count.
    pub verifiers: Vec<Address>,
}

/// A policy that has been announced and is not in force yet.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingPolicy {
    /// Ledger time, in seconds, from which the policy can be adopted.
    pub effective_at: u64,
    pub policy: Policy,
}

/// Another policy was announced. It can be adopted from `effective_at` on.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyAnnounced {
    pub effective_at: u64,
    pub policy: Policy,
}

/// An announced policy took effect.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyAdopted {
    pub policy: Policy,
}

/// An announced policy was taken back before it took effect.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyCancelled {}

/// Failures raised by the guard. The codes start at 5800 so they do not
/// collide with the error codes of the contract that uses the guard.
#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum GuardError {
    /// The policy names no verifiers.
    PolicyNeedsVerifiers = 5801,
    /// The policy names more verifiers than a tally can take.
    PolicyHasTooManyVerifiers = 5802,
    /// The policy names the same verifier twice.
    PolicyHasDuplicateVerifier = 5803,
    /// The threshold is zero or larger than the number of verifiers.
    PolicyThresholdOutOfRange = 5804,
    /// No policy has been stored.
    NoPolicy = 5805,
    /// Fewer verifiers than the threshold have reproduced the wasm.
    NotVerified = 5806,
    /// One of the policy's verifiers rebuilt the recipe and got other bytes.
    Opposed = 5807,
    /// The address is not a contract running wasm.
    NotAWasmContract = 5808,
    /// A notice period of zero seconds is no notice.
    PolicyNoticeIsZero = 5809,
    /// The policy in force sets no notice period, so it cannot be replaced.
    PolicyIsFixed = 5810,
    /// No policy has been announced.
    NoPendingPolicy = 5811,
    /// The announced policy's notice period has not passed.
    PolicyNotYetInEffect = 5812,
}

const POLICY: Symbol = symbol_short!("cs_policy");
const PENDING: Symbol = symbol_short!("cs_next");

/// Panic if the policy could never be satisfied, or would be satisfied by
/// anything.
fn check(env: &Env, policy: &Policy) {
    let named = policy.verifiers.len();
    if named == 0 {
        panic_with_error!(env, GuardError::PolicyNeedsVerifiers);
    }
    if named > MAX_VERIFIERS {
        panic_with_error!(env, GuardError::PolicyHasTooManyVerifiers);
    }
    for (index, verifier) in policy.verifiers.iter().enumerate() {
        if policy
            .verifiers
            .iter()
            .take(index)
            .any(|earlier| earlier == verifier)
        {
            panic_with_error!(env, GuardError::PolicyHasDuplicateVerifier);
        }
    }
    if policy.threshold == 0 || policy.threshold > named {
        panic_with_error!(env, GuardError::PolicyThresholdOutOfRange);
    }
    if policy.notice == Some(0) {
        panic_with_error!(env, GuardError::PolicyNoticeIsZero);
    }
}

/// Store the policy, effective at once, and drop any announced one. Panics if
/// the policy could never be satisfied, or would be satisfied by anything.
///
/// Call this from the constructor and nowhere else: a contract that lets
/// someone call it later lets them choose new verifiers without notice. To
/// change a policy later, use [`announce_policy`] and [`adopt_policy`].
pub fn set_policy(env: &Env, policy: &Policy) {
    check(env, policy);
    env.storage().instance().set(&POLICY, policy);
    env.storage().instance().remove(&PENDING);
}

/// Announce the policy that is to replace the one in force, and return the
/// ledger time from which it can be adopted. Announcing again replaces the
/// earlier announcement and starts the notice period over.
///
/// An announcement does not run out. Once its notice has passed, it can be
/// adopted at any moment until it is cancelled, so whoever relies on the
/// contract should treat it as if it were in force from then on.
///
/// None of the policy functions check who is asking. Do that first.
pub fn announce_policy(env: &Env, next: &Policy) -> u64 {
    let Some(notice) = policy(env).notice else {
        panic_with_error!(env, GuardError::PolicyIsFixed);
    };
    check(env, next);
    let effective_at = env.ledger().timestamp().saturating_add(notice);
    env.storage().instance().set(
        &PENDING,
        &PendingPolicy {
            effective_at,
            policy: next.clone(),
        },
    );
    PolicyAnnounced {
        effective_at,
        policy: next.clone(),
    }
    .publish(env);
    effective_at
}

/// The announced policy, if there is one.
pub fn pending_policy(env: &Env) -> Option<PendingPolicy> {
    env.storage().instance().get(&PENDING)
}

/// Put the announced policy in force. Panics until its notice has passed.
pub fn adopt_policy(env: &Env) {
    let Some(pending) = pending_policy(env) else {
        panic_with_error!(env, GuardError::NoPendingPolicy);
    };
    if env.ledger().timestamp() < pending.effective_at {
        panic_with_error!(env, GuardError::PolicyNotYetInEffect);
    }
    set_policy(env, &pending.policy);
    PolicyAdopted {
        policy: pending.policy,
    }
    .publish(env);
}

/// Take the announced policy back. The one in force stays.
pub fn cancel_policy(env: &Env) {
    if pending_policy(env).is_none() {
        panic_with_error!(env, GuardError::NoPendingPolicy);
    }
    env.storage().instance().remove(&PENDING);
    PolicyCancelled {}.publish(env);
}

/// The stored policy.
pub fn policy(env: &Env) -> Policy {
    env.storage()
        .instance()
        .get(&POLICY)
        .unwrap_or_else(|| panic_with_error!(env, GuardError::NoPolicy))
}

/// The rule itself: enough confirmations, and no objection.
///
/// The registry reports the recipe closest to an unopposed quorum, so if the
/// reported recipe has an objection, every recipe with a confirmation has one.
fn require(env: &Env, policy: &Policy, tally: &Tally) {
    if tally.confirmations < policy.threshold {
        panic_with_error!(env, GuardError::NotVerified);
    }
    if tally.objections > 0 {
        panic_with_error!(env, GuardError::Opposed);
    }
}

/// Panic unless the policy's verifiers have reproduced `wasm_hash`.
pub fn require_verified_wasm(env: &Env, wasm_hash: &BytesN<32>) {
    let policy = policy(env);
    let tally = RegistryClient::new(env, &policy.registry).tally(wasm_hash, &policy.verifiers);
    require(env, &policy, &tally);
}

/// Panic unless the policy's verifiers have reproduced the wasm that
/// `contract` is running right now.
///
/// The registry reads the wasm hash from the ledger, so a contract that
/// passed yesterday and was upgraded since is judged on its new code.
pub fn require_verified_contract(env: &Env, contract: &Address) {
    let policy = policy(env);
    let registry = RegistryClient::new(env, &policy.registry);
    match registry.try_tally_contract(contract, &policy.verifiers) {
        Ok(Ok(found)) => require(env, &policy, &found.tally),
        Err(Ok(RegistryError::NotAWasmContract)) => {
            panic_with_error!(env, GuardError::NotAWasmContract)
        }
        // No tally, no pass.
        _ => panic_with_error!(env, GuardError::NotVerified),
    }
}

/// Replace the current contract's code with `new_wasm_hash`, but only if the
/// policy's verifiers have reproduced it.
///
/// The guard does not check who is asking. Do that first.
///
/// It only judges upgrades that come through here. Give the contract no other
/// way to change its code, and deploy it from a wasm hash: a contract deployed
/// from an external reference (`ContractExecutable::ExternalRef`) gets new code
/// whenever the reference's owner says so, and is not asked.
pub fn upgrade(env: &Env, new_wasm_hash: &BytesN<32>) {
    require_verified_wasm(env, new_wasm_hash);
    env.deployer()
        .update_current_contract(ContractExecutable::Wasm(new_wasm_hash.clone()));
}
