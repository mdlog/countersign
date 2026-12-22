use countersign_interface::{Error, Outcome, Statement};
use soroban_sdk::testutils::storage::Persistent as _;
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _, MockAuth, MockAuthInvoke};
use soroban_sdk::{Address, Event as _, IntoVal};

use super::{hash, recipe, Fixture};
use crate::{Attested, DataKey, Proposed, Requested, Retracted};

#[test]
fn a_statement_can_be_read_back() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    f.env.ledger().set_sequence_number(1234);
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    f.client()
        .attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);

    assert_eq!(
        f.client().statement(&verifier, &wasm),
        Some(Statement {
            recipe_id,
            outcome: Outcome::Reproduced,
            ledger: 1234
        })
    );
}

#[test]
fn a_verifier_that_said_nothing_has_no_statement() {
    let f = Fixture::new();
    let verifier = Address::generate(&f.env);
    assert_eq!(f.client().statement(&verifier, &hash(&f.env, 0xaa)), None);
}

#[test]
fn attesting_requires_the_verifier_to_authorize_exactly_this_statement() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    f.client()
        .attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);

    let auths = f.env.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(auths[0].0, verifier);
}

#[test]
fn nobody_can_attest_in_a_verifiers_name() {
    let f = Fixture::new();
    let verifier = Address::generate(&f.env);
    let impostor = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    // The impostor signs; the statement names the verifier.
    let result = f
        .client()
        .mock_auths(&[MockAuth {
            address: &impostor,
            invoke: &MockAuthInvoke {
                contract: &f.id,
                fn_name: "attest",
                args: (&verifier, &wasm, &recipe_id, Outcome::Reproduced).into_val(&f.env),
                sub_invokes: &[],
            },
        }])
        .try_attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);

    assert!(result.is_err());
    assert_eq!(f.client().statement(&verifier, &wasm), None);
}

#[test]
fn a_statement_must_point_at_a_proposed_recipe() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);

    let error = f
        .client()
        .try_attest(
            &verifier,
            &hash(&f.env, 0xaa),
            &hash(&f.env, 0x77),
            &Outcome::Reproduced,
        )
        .unwrap_err()
        .unwrap();

    assert_eq!(error, Error::UnknownRecipe);
}

#[test]
fn a_mismatch_records_the_hash_the_verifier_got_instead() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let got = hash(&f.env, 0xbb);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    f.client().attest(
        &verifier,
        &wasm,
        &recipe_id,
        &Outcome::Mismatch(got.clone()),
    );

    assert_eq!(
        f.client().statement(&verifier, &wasm).unwrap().outcome,
        Outcome::Mismatch(got)
    );
}

#[test]
fn a_mismatch_that_names_the_same_hash_is_rejected() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    let error = f
        .client()
        .try_attest(
            &verifier,
            &wasm,
            &recipe_id,
            &Outcome::Mismatch(wasm.clone()),
        )
        .unwrap_err()
        .unwrap();

    assert_eq!(error, Error::ContradictoryOutcome);
}

#[test]
fn a_new_statement_replaces_the_verifiers_earlier_one() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let first = f.client().propose(&recipe(&f.env, 1));
    let second = f.client().propose(&recipe(&f.env, 2));
    f.client().attest(
        &verifier,
        &wasm,
        &first,
        &Outcome::Mismatch(hash(&f.env, 0xbb)),
    );
    f.env.ledger().set_sequence_number(50);

    f.client()
        .attest(&verifier, &wasm, &second, &Outcome::Reproduced);

    assert_eq!(
        f.client().statement(&verifier, &wasm),
        Some(Statement {
            recipe_id: second,
            outcome: Outcome::Reproduced,
            ledger: 50
        })
    );
}

#[test]
fn statements_by_different_verifiers_do_not_touch_each_other() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let (one, two) = (Address::generate(&f.env), Address::generate(&f.env));
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    f.client()
        .attest(&one, &wasm, &recipe_id, &Outcome::Reproduced);
    f.client().attest(
        &two,
        &wasm,
        &recipe_id,
        &Outcome::Mismatch(hash(&f.env, 0xbb)),
    );

    assert_eq!(
        f.client().statement(&one, &wasm).unwrap().outcome,
        Outcome::Reproduced
    );
}

#[test]
fn statements_about_different_wasms_do_not_touch_each_other() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    f.client().attest(
        &verifier,
        &hash(&f.env, 0xaa),
        &recipe_id,
        &Outcome::Reproduced,
    );

    assert_eq!(f.client().statement(&verifier, &hash(&f.env, 0xab)), None);
}

// ---------------------------------------------------------------- retract

#[test]
fn a_retracted_statement_is_gone() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));
    f.client()
        .attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);

    f.client().retract(&verifier, &wasm);

    assert_eq!(f.client().statement(&verifier, &wasm), None);
}

#[test]
fn retracting_leaves_the_recipe_in_place() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));
    f.client()
        .attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);

    f.client().retract(&verifier, &wasm);

    assert!(f.client().recipe(&recipe_id).is_some());
}

#[test]
fn there_is_nothing_to_retract_without_a_statement() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);

    let error = f
        .client()
        .try_retract(&verifier, &hash(&f.env, 0xaa))
        .unwrap_err()
        .unwrap();

    assert_eq!(error, Error::NoStatement);
}

#[test]
fn nobody_can_retract_a_verifiers_statement_for_them() {
    let f = Fixture::new();
    let verifier = Address::generate(&f.env);
    let impostor = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));
    f.env.mock_all_auths();
    f.client()
        .attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);

    let result = f
        .client()
        .mock_auths(&[MockAuth {
            address: &impostor,
            invoke: &MockAuthInvoke {
                contract: &f.id,
                fn_name: "retract",
                args: (&verifier, &wasm).into_val(&f.env),
                sub_invokes: &[],
            },
        }])
        .try_retract(&verifier, &wasm);

    assert!(result.is_err());
    assert!(f.client().statement(&verifier, &wasm).is_some());
}

// ----------------------------------------------------------------- events

#[test]
fn proposing_a_new_recipe_publishes_an_event() {
    let f = Fixture::new();

    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    assert_eq!(
        f.env.events().all(),
        std::vec![Proposed { recipe_id }.to_xdr(&f.env, &f.id)]
    );
}

#[test]
fn proposing_a_stored_recipe_again_publishes_nothing() {
    let f = Fixture::new();
    f.client().propose(&recipe(&f.env, 1));

    f.client().propose(&recipe(&f.env, 1));

    assert_eq!(f.env.events().all(), std::vec![]);
}

#[test]
fn attesting_publishes_an_event() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    f.client()
        .attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);

    assert_eq!(
        f.env.events().all(),
        std::vec![Attested {
            wasm_hash: wasm,
            verifier,
            recipe_id,
            outcome: Outcome::Reproduced
        }
        .to_xdr(&f.env, &f.id)]
    );
}

#[test]
fn retracting_publishes_an_event() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));
    f.client()
        .attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);

    f.client().retract(&verifier, &wasm);

    assert_eq!(
        f.env.events().all(),
        std::vec![Retracted {
            wasm_hash: wasm,
            verifier
        }
        .to_xdr(&f.env, &f.id)]
    );
}

// ------------------------------------------------------------- lifetimes

fn ttl(f: &Fixture, key: &DataKey) -> u32 {
    f.env
        .as_contract(&f.id, || f.env.storage().persistent().get_ttl(key))
}

#[test]
fn a_new_recipe_lives_as_long_as_the_network_allows() {
    let f = Fixture::new();
    let longest = f.env.storage().max_ttl();

    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    assert_eq!(ttl(&f, &DataKey::Recipe(recipe_id)), longest);
}

#[test]
fn a_new_statement_lives_as_long_as_the_network_allows() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let longest = f.env.storage().max_ttl();
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    f.client()
        .attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);

    assert_eq!(ttl(&f, &DataKey::Statement(verifier, wasm)), longest);
}

#[test]
fn attesting_also_keeps_the_recipe_alive() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let longest = f.env.storage().max_ttl();
    let verifier = Address::generate(&f.env);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));
    f.env
        .ledger()
        .with_mut(|ledger| ledger.sequence_number += 100_000);
    assert_eq!(
        ttl(&f, &DataKey::Recipe(recipe_id.clone())),
        longest - 100_000
    );

    f.client().attest(
        &verifier,
        &hash(&f.env, 0xaa),
        &recipe_id,
        &Outcome::Reproduced,
    );

    assert_eq!(ttl(&f, &DataKey::Recipe(recipe_id)), longest);
}

#[test]
fn anyone_can_renew_a_statement_and_its_recipe() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let longest = f.env.storage().max_ttl();
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));
    f.client()
        .attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);
    f.env
        .ledger()
        .with_mut(|ledger| ledger.sequence_number += 100_000);
    f.env.set_auths(&[]);

    f.client().renew(&verifier, &wasm);

    assert_eq!(f.env.auths(), std::vec![]);
    assert_eq!(ttl(&f, &DataKey::Statement(verifier, wasm)), longest);
    assert_eq!(ttl(&f, &DataKey::Recipe(recipe_id)), longest);
}

#[test]
fn there_is_nothing_to_renew_without_a_statement() {
    let f = Fixture::new();
    let verifier = Address::generate(&f.env);

    let error = f
        .client()
        .try_renew(&verifier, &hash(&f.env, 0xaa))
        .unwrap_err()
        .unwrap();

    assert_eq!(error, Error::NoStatement);
}

/// The registry's own code and instance are rented like any other entry.
/// Whoever writes pays for what they write and no more: a verifier is never
/// handed the registry's rent because they happened to call next.
#[test]
fn writing_does_not_extend_the_registrys_own_lifetime() {
    use soroban_sdk::testutils::storage::Instance as _;

    let f = Fixture::new();
    let own_ttl = || {
        f.env
            .as_contract(&f.id, || f.env.storage().instance().get_ttl())
    };
    let before = own_ttl();
    assert!(before < f.env.storage().max_ttl());
    let verifier = Address::generate(&f.env);
    let wasm = hash(&f.env, 7);
    f.env.mock_all_auths();

    let recipe_id = f.client().propose(&recipe(&f.env, 1));
    assert_eq!(own_ttl(), before);
    f.client()
        .attest(&verifier, &wasm, &recipe_id, &Outcome::Reproduced);
    assert_eq!(own_ttl(), before);
    f.client().renew(&verifier, &wasm);
    assert_eq!(own_ttl(), before);
    f.client().retract(&verifier, &wasm);
    assert_eq!(own_ttl(), before);
}

// --------------------------------------------------------------- requests

#[test]
fn a_request_is_announced_and_stores_nothing() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let author = Address::generate(&f.env);
    let wasm = hash(&f.env, 0xaa);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    f.client().request(&author, &wasm, &recipe_id);

    assert_eq!(
        f.env.events().all(),
        std::vec![Requested {
            wasm_hash: wasm.clone(),
            author: author.clone(),
            recipe_id
        }
        .to_xdr(&f.env, &f.id)]
    );
    // Asking for a check is not a statement about the wasm.
    assert_eq!(f.client().statement(&author, &wasm), None);
}

#[test]
fn a_request_is_signed_by_its_author() {
    let f = Fixture::new();
    let author = Address::generate(&f.env);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));

    assert!(f
        .client()
        .try_request(&author, &hash(&f.env, 0xaa), &recipe_id)
        .is_err());
}

#[test]
fn a_request_must_point_at_a_proposed_recipe() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let author = Address::generate(&f.env);

    let error = f
        .client()
        .try_request(&author, &hash(&f.env, 0xaa), &hash(&f.env, 0x77))
        .unwrap_err()
        .unwrap();

    assert_eq!(error, Error::UnknownRecipe);
}
