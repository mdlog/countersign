//! `tally_contract` asks the ledger which wasm a contract is running, so these
//! tests need real wasm. `fixtures/probe` is a tiny contract that can replace
//! its own code; `fixtures/rebuild.sh` rebuilds the two versions used here.

use countersign_interface::{ContractTally, Error, Outcome, Tally};
use soroban_sdk::testutils::Address as _;
use soroban_sdk::{vec, Address, BytesN, Env, IntoVal, Symbol};

use super::{recipe, Fixture};

const PROBE_V1: &[u8] = include_bytes!("../../../../fixtures/probe_v1.wasm");
const PROBE_V2: &[u8] = include_bytes!("../../../../fixtures/probe_v2.wasm");

fn upload(env: &Env, wasm: &[u8]) -> BytesN<32> {
    env.deployer().upload_contract_wasm(wasm)
}

#[test]
fn the_registry_reads_the_contracts_wasm_hash_from_the_ledger() {
    let f = Fixture::new();
    let v1 = upload(&f.env, PROBE_V1);
    let probe = f.env.register(PROBE_V1, ());
    let verifier = Address::generate(&f.env);

    let found = f.client().tally_contract(&probe, &vec![&f.env, verifier]);

    assert_eq!(found.wasm_hash, v1);
}

#[test]
fn a_contracts_tally_is_the_tally_of_the_wasm_it_runs() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let v1 = upload(&f.env, PROBE_V1);
    let probe = f.env.register(PROBE_V1, ());
    let verifier = Address::generate(&f.env);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));
    f.client()
        .attest(&verifier, &v1, &recipe_id, &Outcome::Reproduced);
    let named = vec![&f.env, verifier];

    let found = f.client().tally_contract(&probe, &named);

    assert_eq!(
        found,
        ContractTally {
            wasm_hash: v1.clone(),
            tally: f.client().tally(&v1, &named)
        }
    );
    assert_eq!(found.tally.confirmations, 1);
}

#[test]
fn after_an_upgrade_the_tally_is_about_the_new_code() {
    let f = Fixture::new();
    f.env.mock_all_auths();
    let v1 = upload(&f.env, PROBE_V1);
    let v2 = upload(&f.env, PROBE_V2);
    let probe = f.env.register(PROBE_V1, ());
    let verifier = Address::generate(&f.env);
    let recipe_id = f.client().propose(&recipe(&f.env, 1));
    f.client()
        .attest(&verifier, &v1, &recipe_id, &Outcome::Reproduced);
    let named = vec![&f.env, verifier];
    assert_eq!(
        f.client()
            .tally_contract(&probe, &named)
            .tally
            .confirmations,
        1
    );

    f.env.invoke_contract::<()>(
        &probe,
        &Symbol::new(&f.env, "upgrade"),
        (v2.clone(),).into_val(&f.env),
    );

    assert_eq!(
        f.client().tally_contract(&probe, &named),
        ContractTally {
            wasm_hash: v2,
            tally: Tally {
                recipe_id: None,
                confirmations: 0,
                objections: 0,
                silent: 1
            },
        }
    );
}

#[test]
fn an_address_with_nothing_behind_it_is_not_a_wasm_contract() {
    let f = Fixture::new();
    let nothing = Address::generate(&f.env);
    let verifier = Address::generate(&f.env);

    let error = f
        .client()
        .try_tally_contract(&nothing, &vec![&f.env, verifier])
        .unwrap_err()
        .unwrap();

    assert_eq!(error, Error::NotAWasmContract);
}

#[test]
fn a_stellar_asset_contract_is_not_a_wasm_contract() {
    let f = Fixture::new();
    let issuer = Address::generate(&f.env);
    let asset = f.env.register_stellar_asset_contract_v2(issuer).address();
    let verifier = Address::generate(&f.env);

    let error = f
        .client()
        .try_tally_contract(&asset, &vec![&f.env, verifier])
        .unwrap_err()
        .unwrap();

    assert_eq!(error, Error::NotAWasmContract);
}

#[test]
fn the_verifier_list_is_checked_for_a_contract_tally_too() {
    let f = Fixture::new();
    upload(&f.env, PROBE_V1);
    let probe = f.env.register(PROBE_V1, ());

    let error = f
        .client()
        .try_tally_contract(&probe, &vec![&f.env])
        .unwrap_err()
        .unwrap();

    assert_eq!(error, Error::NoVerifiers);
}
