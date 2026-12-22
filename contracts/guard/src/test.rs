use countersign_interface::{Outcome, Recipe, RegistryClient, MAX_VERIFIERS};
use countersign_registry::RegistryContract;
use proptest::prelude::*;
use soroban_sdk::testutils::{Address as _, EnvTestConfig, Ledger as _};
use soroban_sdk::{contract, contractimpl, vec, Address, BytesN, Env, Error, String, Vec};
use std::vec::Vec as StdVec;

use crate::{GuardError, PendingPolicy, Policy};

// Real wasm, because replacing a contract's code and reading which code a
// contract runs both go through the ledger. See the registry's fixtures.
const PROBE_V1: &[u8] = include_bytes!("../../../fixtures/probe_v1.wasm");
const PROBE_V2: &[u8] = include_bytes!("../../../fixtures/probe_v2.wasm");

/// A contract that does nothing but use the guard.
#[contract]
struct Host;

#[contractimpl]
impl Host {
    pub fn set_policy(env: Env, policy: Policy) {
        crate::set_policy(&env, &policy);
    }

    pub fn policy(env: Env) -> Policy {
        crate::policy(&env)
    }

    pub fn announce_policy(env: Env, policy: Policy) -> u64 {
        crate::announce_policy(&env, &policy)
    }

    pub fn pending_policy(env: Env) -> Option<PendingPolicy> {
        crate::pending_policy(&env)
    }

    pub fn adopt_policy(env: Env) {
        crate::adopt_policy(&env);
    }

    pub fn cancel_policy(env: Env) {
        crate::cancel_policy(&env);
    }

    pub fn check_wasm(env: Env, wasm_hash: BytesN<32>) {
        crate::require_verified_wasm(&env, &wasm_hash);
    }

    pub fn check_contract(env: Env, contract: Address) {
        crate::require_verified_contract(&env, &contract);
    }

    pub fn upgrade(env: Env, new_wasm_hash: BytesN<32>) {
        crate::upgrade(&env, &new_wasm_hash);
    }
}

struct Scene {
    env: Env,
    registry: Address,
    host: Address,
    verifiers: StdVec<Address>,
    recipes: StdVec<BytesN<32>>,
}

impl Scene {
    fn new(verifiers: usize, recipes: u8) -> Self {
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        env.mock_all_auths();
        let registry = env.register(RegistryContract, ());
        let host = env.register(Host, ());
        let verifiers = (0..verifiers).map(|_| Address::generate(&env)).collect();
        let client = RegistryClient::new(&env, &registry);
        let recipes = (0..recipes)
            .map(|source| {
                client.propose(&Recipe {
                    bldarg: vec![&env],
                    bldimg: String::from_str(
                        &env,
                        "docker.io/stellar/stellar-cli:30.0.1@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb",
                    ),
                    bldopt: vec![&env, String::from_str(&env, "--locked")],
                    source_sha256: BytesN::from_array(&env, &[source; 32]),
                    source_uri: None,
                })
            })
            .collect();
        Scene {
            env,
            registry,
            host,
            verifiers,
            recipes,
        }
    }

    fn registry(&self) -> RegistryClient<'_> {
        RegistryClient::new(&self.env, &self.registry)
    }

    fn host(&self) -> HostClient<'_> {
        HostClient::new(&self.env, &self.host)
    }

    fn named(&self, indexes: &[usize]) -> Vec<Address> {
        let mut named = vec![&self.env];
        for &i in indexes {
            named.push_back(self.verifiers[i].clone());
        }
        named
    }

    /// Store a policy that trusts the given verifiers.
    fn trust(&self, indexes: &[usize], threshold: u32) {
        self.host()
            .set_policy(&self.policy(indexes, threshold, None));
    }

    fn policy(&self, indexes: &[usize], threshold: u32, notice: Option<u64>) -> Policy {
        Policy {
            notice,
            registry: self.registry.clone(),
            threshold,
            verifiers: self.named(indexes),
        }
    }

    /// Let `seconds` pass on the ledger's clock.
    fn wait(&self, seconds: u64) {
        self.env
            .ledger()
            .with_mut(|ledger| ledger.timestamp += seconds);
    }

    fn reproduced(&self, verifier: usize, wasm: &BytesN<32>, recipe: usize) {
        self.registry().attest(
            &self.verifiers[verifier],
            wasm,
            &self.recipes[recipe],
            &Outcome::Reproduced,
        );
    }

    fn mismatch(&self, verifier: usize, wasm: &BytesN<32>, recipe: usize) {
        let got = BytesN::from_array(&self.env, &[0xbb; 32]);
        self.registry().attest(
            &self.verifiers[verifier],
            wasm,
            &self.recipes[recipe],
            &Outcome::Mismatch(got),
        );
    }

    fn wasm(&self, byte: u8) -> BytesN<32> {
        BytesN::from_array(&self.env, &[byte; 32])
    }

    /// The wasm hash the ledger has for a contract.
    fn running(&self, contract: &Address) -> BytesN<32> {
        self.registry()
            .tally_contract(contract, &self.named(&[0]))
            .wasm_hash
    }
}

/// The guard error a call failed with.
fn refused<T: core::fmt::Debug, E: core::fmt::Debug>(
    result: Result<T, Result<Error, E>>,
) -> GuardError {
    let error = result
        .expect_err("the call should have been refused")
        .expect("a contract error");
    for candidate in [
        GuardError::PolicyNeedsVerifiers,
        GuardError::PolicyHasTooManyVerifiers,
        GuardError::PolicyHasDuplicateVerifier,
        GuardError::PolicyThresholdOutOfRange,
        GuardError::NoPolicy,
        GuardError::NotVerified,
        GuardError::Opposed,
        GuardError::NotAWasmContract,
        GuardError::PolicyNoticeIsZero,
        GuardError::PolicyIsFixed,
        GuardError::NoPendingPolicy,
        GuardError::PolicyNotYetInEffect,
    ] {
        if error == Error::from(candidate) {
            return candidate;
        }
    }
    panic!("not a guard error: {error:?}");
}

// ----------------------------------------------------------------- policy

#[test]
fn a_stored_policy_can_be_read_back() {
    let s = Scene::new(3, 0);
    let policy = Policy {
        notice: None,
        registry: s.registry.clone(),
        threshold: 2,
        verifiers: s.named(&[0, 1, 2]),
    };

    s.host().set_policy(&policy);

    assert_eq!(s.host().policy(), policy);
}

#[test]
fn there_is_no_policy_until_one_is_stored() {
    let s = Scene::new(1, 0);
    assert_eq!(refused(s.host().try_policy()), GuardError::NoPolicy);
}

#[test]
fn a_policy_must_name_a_verifier() {
    let s = Scene::new(1, 0);
    let policy = Policy {
        notice: None,
        registry: s.registry.clone(),
        threshold: 1,
        verifiers: s.named(&[]),
    };
    assert_eq!(
        refused(s.host().try_set_policy(&policy)),
        GuardError::PolicyNeedsVerifiers
    );
}

#[test]
fn a_policy_may_name_as_many_verifiers_as_a_tally_takes_and_no_more() {
    let s = Scene::new(MAX_VERIFIERS as usize + 1, 0);
    let everyone: StdVec<usize> = (0..=MAX_VERIFIERS as usize).collect();
    s.trust(&everyone[..MAX_VERIFIERS as usize], 1);

    let policy = Policy {
        notice: None,
        registry: s.registry.clone(),
        threshold: 1,
        verifiers: s.named(&everyone),
    };
    assert_eq!(
        refused(s.host().try_set_policy(&policy)),
        GuardError::PolicyHasTooManyVerifiers
    );
}

#[test]
fn a_policy_may_not_name_a_verifier_twice() {
    let s = Scene::new(2, 0);
    let policy = Policy {
        notice: None,
        registry: s.registry.clone(),
        threshold: 1,
        verifiers: s.named(&[0, 1, 0]),
    };
    assert_eq!(
        refused(s.host().try_set_policy(&policy)),
        GuardError::PolicyHasDuplicateVerifier
    );
}

#[test]
fn a_threshold_of_zero_would_let_anything_through_and_is_refused() {
    let s = Scene::new(2, 0);
    let policy = Policy {
        notice: None,
        registry: s.registry.clone(),
        threshold: 0,
        verifiers: s.named(&[0, 1]),
    };
    assert_eq!(
        refused(s.host().try_set_policy(&policy)),
        GuardError::PolicyThresholdOutOfRange
    );
}

#[test]
fn a_threshold_above_the_number_of_verifiers_could_never_be_met_and_is_refused() {
    let s = Scene::new(2, 0);
    let policy = Policy {
        notice: None,
        registry: s.registry.clone(),
        threshold: 3,
        verifiers: s.named(&[0, 1]),
    };
    assert_eq!(
        refused(s.host().try_set_policy(&policy)),
        GuardError::PolicyThresholdOutOfRange
    );
}

#[test]
fn a_refused_policy_does_not_replace_the_stored_one() {
    let s = Scene::new(2, 0);
    s.trust(&[0, 1], 2);
    let stored = s.host().policy();

    let bad = Policy {
        notice: None,
        registry: s.registry.clone(),
        threshold: 0,
        verifiers: s.named(&[0]),
    };
    let _ = s.host().try_set_policy(&bad);

    assert_eq!(s.host().policy(), stored);
}

// --------------------------------------------------- changing the policy

const DAY: u64 = 24 * 60 * 60;

#[test]
fn a_policy_without_a_notice_period_can_never_be_changed() {
    let s = Scene::new(2, 0);
    s.trust(&[0], 1);

    let other = s.policy(&[1], 1, None);

    assert_eq!(
        refused(s.host().try_announce_policy(&other)),
        GuardError::PolicyIsFixed
    );
    assert_eq!(s.host().pending_policy(), None);
}

#[test]
fn a_notice_period_of_zero_would_be_no_notice_and_is_refused() {
    let s = Scene::new(1, 0);
    let policy = s.policy(&[0], 1, Some(0));
    assert_eq!(
        refused(s.host().try_set_policy(&policy)),
        GuardError::PolicyNoticeIsZero
    );
}

#[test]
fn an_announced_policy_is_public_but_changes_nothing_yet() {
    let s = Scene::new(2, 1);
    s.wait(1_000);
    let old = s.policy(&[0], 1, Some(3 * DAY));
    let new = s.policy(&[1], 1, Some(3 * DAY));
    s.host().set_policy(&old);
    s.reproduced(1, &s.wasm(1), 0);

    let effective_at = s.host().announce_policy(&new);

    assert_eq!(effective_at, 1_000 + 3 * DAY);
    assert_eq!(s.host().policy(), old);
    assert_eq!(
        s.host().pending_policy(),
        Some(PendingPolicy {
            effective_at,
            policy: new
        })
    );
    // The new policy would accept this wasm; the one in force does not.
    assert_eq!(
        refused(s.host().try_check_wasm(&s.wasm(1))),
        GuardError::NotVerified
    );
}

#[test]
fn an_announced_policy_cannot_be_adopted_a_second_early() {
    let s = Scene::new(2, 0);
    let old = s.policy(&[0], 1, Some(3 * DAY));
    s.host().set_policy(&old);
    s.host().announce_policy(&s.policy(&[1], 1, Some(3 * DAY)));

    s.wait(3 * DAY - 1);

    assert_eq!(
        refused(s.host().try_adopt_policy()),
        GuardError::PolicyNotYetInEffect
    );
    assert_eq!(s.host().policy(), old);
}

#[test]
fn an_announced_policy_takes_over_once_its_notice_has_passed() {
    let s = Scene::new(2, 1);
    s.host().set_policy(&s.policy(&[0], 1, Some(3 * DAY)));
    let new = s.policy(&[1], 1, Some(DAY));
    s.host().announce_policy(&new);
    s.reproduced(1, &s.wasm(1), 0);
    s.wait(3 * DAY);

    s.host().adopt_policy();

    assert_eq!(s.host().policy(), new);
    assert_eq!(s.host().pending_policy(), None);
    s.host().check_wasm(&s.wasm(1));
}

#[test]
fn waiting_out_the_notice_does_not_let_unverified_code_through() {
    let s = Scene::new(2, 1);
    s.host().set_policy(&s.policy(&[0], 1, Some(DAY)));
    s.host().announce_policy(&s.policy(&[1], 1, Some(DAY)));
    s.wait(DAY);
    s.host().adopt_policy();
    let v2 = s.env.deployer().upload_contract_wasm(PROBE_V2);

    assert_eq!(refused(s.host().try_upgrade(&v2)), GuardError::NotVerified);
}

#[test]
fn announcing_again_starts_the_notice_over() {
    let s = Scene::new(3, 0);
    s.host().set_policy(&s.policy(&[0], 1, Some(DAY)));
    s.host().announce_policy(&s.policy(&[1], 1, Some(DAY)));
    s.wait(DAY - 1);

    s.host().announce_policy(&s.policy(&[2], 1, Some(DAY)));
    s.wait(1);

    assert_eq!(
        refused(s.host().try_adopt_policy()),
        GuardError::PolicyNotYetInEffect
    );
}

#[test]
fn a_cancelled_announcement_cannot_be_adopted() {
    let s = Scene::new(2, 0);
    let old = s.policy(&[0], 1, Some(DAY));
    s.host().set_policy(&old);
    s.host().announce_policy(&s.policy(&[1], 1, Some(DAY)));

    s.host().cancel_policy();
    s.wait(DAY);

    assert_eq!(
        refused(s.host().try_adopt_policy()),
        GuardError::NoPendingPolicy
    );
    assert_eq!(s.host().policy(), old);
}

#[test]
fn there_is_nothing_to_adopt_or_cancel_before_an_announcement() {
    let s = Scene::new(1, 0);
    s.host().set_policy(&s.policy(&[0], 1, Some(DAY)));
    assert_eq!(
        refused(s.host().try_adopt_policy()),
        GuardError::NoPendingPolicy
    );
    assert_eq!(
        refused(s.host().try_cancel_policy()),
        GuardError::NoPendingPolicy
    );
}

#[test]
fn a_policy_that_could_never_work_cannot_be_announced() {
    let s = Scene::new(2, 0);
    s.host().set_policy(&s.policy(&[0], 1, Some(DAY)));
    assert_eq!(
        refused(
            s.host()
                .try_announce_policy(&s.policy(&[0, 1], 3, Some(DAY)))
        ),
        GuardError::PolicyThresholdOutOfRange
    );
}

/// Storing a policy outright settles the matter. An older announcement must
/// not be able to replace it later.
#[test]
fn storing_a_policy_drops_an_older_announcement() {
    let s = Scene::new(3, 0);
    s.host().set_policy(&s.policy(&[0], 1, Some(DAY)));
    s.host().announce_policy(&s.policy(&[1], 1, Some(DAY)));
    s.host().set_policy(&s.policy(&[2], 1, Some(DAY)));
    s.wait(DAY);

    assert_eq!(
        refused(s.host().try_adopt_policy()),
        GuardError::NoPendingPolicy
    );
}

#[test]
fn the_longest_notice_period_does_not_overflow() {
    let s = Scene::new(2, 0);
    s.wait(1_000);
    s.host().set_policy(&s.policy(&[0], 1, Some(u64::MAX)));
    assert_eq!(s.host().announce_policy(&s.policy(&[1], 1, None)), u64::MAX);
}

// ------------------------------------------------------- a wasm by its hash

#[test]
fn a_wasm_reproduced_by_enough_trusted_verifiers_passes() {
    let s = Scene::new(3, 1);
    s.trust(&[0, 1, 2], 2);
    s.reproduced(0, &s.wasm(1), 0);
    s.reproduced(1, &s.wasm(1), 0);

    s.host().check_wasm(&s.wasm(1));
}

#[test]
fn a_wasm_reproduced_by_too_few_trusted_verifiers_is_refused() {
    let s = Scene::new(3, 1);
    s.trust(&[0, 1, 2], 2);
    s.reproduced(0, &s.wasm(1), 0);

    assert_eq!(
        refused(s.host().try_check_wasm(&s.wasm(1))),
        GuardError::NotVerified
    );
}

#[test]
fn a_wasm_nobody_has_said_anything_about_is_refused() {
    let s = Scene::new(3, 1);
    s.trust(&[0, 1, 2], 1);

    assert_eq!(
        refused(s.host().try_check_wasm(&s.wasm(1))),
        GuardError::NotVerified
    );
}

#[test]
fn verifiers_outside_the_policy_do_not_count() {
    let s = Scene::new(4, 1);
    s.trust(&[0, 1], 2);
    s.reproduced(0, &s.wasm(1), 0);
    s.reproduced(2, &s.wasm(1), 0);
    s.reproduced(3, &s.wasm(1), 0);

    assert_eq!(
        refused(s.host().try_check_wasm(&s.wasm(1))),
        GuardError::NotVerified
    );
}

#[test]
fn an_objection_from_a_trusted_verifier_refuses_a_wasm_that_has_enough_confirmations() {
    let s = Scene::new(3, 1);
    s.trust(&[0, 1, 2], 2);
    s.reproduced(0, &s.wasm(1), 0);
    s.reproduced(1, &s.wasm(1), 0);
    s.mismatch(2, &s.wasm(1), 0);

    assert_eq!(
        refused(s.host().try_check_wasm(&s.wasm(1))),
        GuardError::Opposed
    );
}

#[test]
fn an_objection_from_outside_the_policy_changes_nothing() {
    let s = Scene::new(3, 1);
    s.trust(&[0, 1], 2);
    s.reproduced(0, &s.wasm(1), 0);
    s.reproduced(1, &s.wasm(1), 0);
    s.mismatch(2, &s.wasm(1), 0);

    s.host().check_wasm(&s.wasm(1));
}

#[test]
fn confirmations_split_across_two_recipes_do_not_add_up() {
    let s = Scene::new(2, 2);
    s.trust(&[0, 1], 2);
    s.reproduced(0, &s.wasm(1), 0);
    s.reproduced(1, &s.wasm(1), 1);

    assert_eq!(
        refused(s.host().try_check_wasm(&s.wasm(1))),
        GuardError::NotVerified
    );
}

/// A statement nobody renews is archived, not erased: the network does not let
/// a transaction read an archived entry as absent, only restore it and read
/// what it says. The SDK's test environment does the same. So nobody can wait
/// until an objection has gone away.
#[test]
fn an_objection_left_past_its_lifetime_still_refuses_a_wasm() {
    let s = Scene::new(3, 1);
    s.trust(&[0, 1, 2], 2);
    let wasm = s.wasm(1);
    s.reproduced(0, &wasm, 0);
    s.reproduced(1, &wasm, 0);
    s.mismatch(2, &wasm, 0);
    let longest = s.env.storage().max_ttl();

    s.env
        .ledger()
        .with_mut(|ledger| ledger.sequence_number += longest + 1);

    assert_eq!(refused(s.host().try_check_wasm(&wasm)), GuardError::Opposed);
}

/// The other side of the same rule: a confirmation does not lapse either. A
/// verifier who no longer stands by one has to retract it.
#[test]
fn a_confirmation_left_past_its_lifetime_still_counts() {
    let s = Scene::new(1, 1);
    s.trust(&[0], 1);
    let wasm = s.wasm(1);
    s.reproduced(0, &wasm, 0);
    let longest = s.env.storage().max_ttl();

    s.env
        .ledger()
        .with_mut(|ledger| ledger.sequence_number += longest + 1);

    s.host().check_wasm(&wasm);
}

#[test]
fn checking_a_wasm_before_a_policy_is_stored_is_refused() {
    let s = Scene::new(1, 1);
    assert_eq!(
        refused(s.host().try_check_wasm(&s.wasm(1))),
        GuardError::NoPolicy
    );
}

// ------------------------------------------------- a contract by its address

#[test]
fn a_contract_running_verified_code_passes() {
    let s = Scene::new(2, 1);
    s.trust(&[0, 1], 2);
    let v1 = s.env.deployer().upload_contract_wasm(PROBE_V1);
    let other = s.env.register(PROBE_V1, ());
    s.reproduced(0, &v1, 0);
    s.reproduced(1, &v1, 0);

    s.host().check_contract(&other);
}

#[test]
fn a_contract_that_upgraded_to_unverified_code_no_longer_passes() {
    let s = Scene::new(2, 1);
    s.trust(&[0, 1], 2);
    let v1 = s.env.deployer().upload_contract_wasm(PROBE_V1);
    let v2 = s.env.deployer().upload_contract_wasm(PROBE_V2);
    let other = s.env.register(PROBE_V1, ());
    s.reproduced(0, &v1, 0);
    s.reproduced(1, &v1, 0);
    s.host().check_contract(&other);

    probe::Client::new(&s.env, &other).upgrade(&v2);

    assert_eq!(
        refused(s.host().try_check_contract(&other)),
        GuardError::NotVerified
    );
}

#[test]
fn an_address_that_is_not_a_wasm_contract_is_refused() {
    let s = Scene::new(1, 1);
    s.trust(&[0], 1);
    let nothing = Address::generate(&s.env);

    assert_eq!(
        refused(s.host().try_check_contract(&nothing)),
        GuardError::NotAWasmContract
    );
}

// ---------------------------------------------------------------- upgrade

#[test]
fn an_upgrade_to_verified_code_goes_through() {
    let s = Scene::new(2, 1);
    s.trust(&[0, 1], 2);
    let v2 = s.env.deployer().upload_contract_wasm(PROBE_V2);
    s.reproduced(0, &v2, 0);
    s.reproduced(1, &v2, 0);

    s.host().upgrade(&v2);

    assert_eq!(s.running(&s.host), v2);
    assert_eq!(probe::Client::new(&s.env, &s.host).version(), 2);
}

#[test]
fn an_upgrade_to_unverified_code_is_refused_and_the_code_stays() {
    let s = Scene::new(2, 1);
    s.trust(&[0, 1], 2);
    let v2 = s.env.deployer().upload_contract_wasm(PROBE_V2);
    s.reproduced(0, &v2, 0);
    let before = s.running(&s.host);

    assert_eq!(refused(s.host().try_upgrade(&v2)), GuardError::NotVerified);

    assert_eq!(s.running(&s.host), before);
    assert_eq!(s.host().policy().threshold, 2);
}

#[test]
fn an_upgrade_a_trusted_verifier_objects_to_is_refused() {
    let s = Scene::new(3, 1);
    s.trust(&[0, 1, 2], 2);
    let v2 = s.env.deployer().upload_contract_wasm(PROBE_V2);
    s.reproduced(0, &v2, 0);
    s.reproduced(1, &v2, 0);
    s.mismatch(2, &v2, 0);

    assert_eq!(refused(s.host().try_upgrade(&v2)), GuardError::Opposed);
}

mod probe {
    soroban_sdk::contractimport!(file = "../../fixtures/probe_v1.wasm");
}

// ---------------------------------------------------------------- property

const RECIPES: usize = 3;
const POOL: usize = 8;

type Said = Option<(usize, bool)>;

fn scenario() -> impl Strategy<Value = (StdVec<Said>, StdVec<usize>, u32)> {
    let said = proptest::collection::vec(
        proptest::option::weighted(0.8, (0..RECIPES, proptest::bool::weighted(0.85))),
        POOL,
    );
    let trusted = proptest::sample::subsequence((0..POOL).collect::<StdVec<_>>(), 1..=POOL);
    (said, trusted).prop_flat_map(|(said, trusted)| {
        let threshold = 1..=trusted.len() as u32;
        (Just(said), Just(trusted), threshold)
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// The guard lets a wasm through exactly when some recipe has at least
    /// `threshold` confirmations from trusted verifiers and no objection from
    /// any of them.
    #[test]
    fn the_guard_passes_exactly_when_one_recipe_has_an_unopposed_quorum((said, trusted, threshold) in scenario()) {
        let s = Scene::new(POOL, RECIPES as u8);
        s.trust(&trusted, threshold);
        let wasm = s.wasm(1);
        for (verifier, said) in said.iter().enumerate() {
            match said {
                Some((recipe, true)) => s.reproduced(verifier, &wasm, *recipe),
                Some((recipe, false)) => s.mismatch(verifier, &wasm, *recipe),
                None => {}
            }
        }
        let count = |recipe: usize, reproduced: bool| {
            trusted.iter().filter(|&&v| said[v] == Some((recipe, reproduced))).count() as u32
        };
        let should_pass = (0..RECIPES).any(|recipe| count(recipe, true) >= threshold && count(recipe, false) == 0);

        let passed = s.host().try_check_wasm(&wasm).is_ok();

        prop_assert_eq!(passed, should_pass);
    }
}
