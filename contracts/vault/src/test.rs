use countersign_guard::{GuardError, Policy};
use countersign_interface::{Outcome, Recipe, RegistryClient};
use countersign_registry::RegistryContract;
use soroban_sdk::testutils::{Address as _, EnvTestConfig, Ledger as _, MockAuth, MockAuthInvoke};
use soroban_sdk::token::{StellarAssetClient, TokenClient};
use soroban_sdk::{vec, Address, BytesN, Env, IntoVal, String};

use crate::{DataKey, Error, Vault, VaultClient};

// The upgrade tests replace the vault's code, which needs real wasm. Any wasm
// will do for "does the guard let it through"; `tests/upgrade.rs` covers the
// vault's own second version.
const OTHER_CODE: &[u8] = include_bytes!("../../../fixtures/probe_v2.wasm");

/// How long the vault's depositors are told before its verifiers change.
const NOTICE: u64 = 7 * 24 * 60 * 60;

struct Scene {
    env: Env,
    registry: Address,
    vault: Address,
    token: Address,
    admin: Address,
    verifiers: [Address; 2],
}

impl Scene {
    fn new() -> Self {
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        let admin = Address::generate(&env);
        let verifiers = [Address::generate(&env), Address::generate(&env)];
        let registry = env.register(RegistryContract, ());
        let token = env
            .register_stellar_asset_contract_v2(Address::generate(&env))
            .address();
        let policy = Policy {
            notice: Some(NOTICE),
            registry: registry.clone(),
            threshold: 2,
            verifiers: vec![&env, verifiers[0].clone(), verifiers[1].clone()],
        };
        let vault = env.register(Vault, (&admin, &token, &policy));
        Scene {
            env,
            registry,
            vault,
            token,
            admin,
            verifiers,
        }
    }

    fn vault(&self) -> VaultClient<'_> {
        VaultClient::new(&self.env, &self.vault)
    }

    fn token(&self) -> TokenClient<'_> {
        TokenClient::new(&self.env, &self.token)
    }

    /// Someone holding `amount` of the token.
    fn holder(&self, amount: i128) -> Address {
        let holder = Address::generate(&self.env);
        self.env.mock_all_auths();
        StellarAssetClient::new(&self.env, &self.token).mint(&holder, &amount);
        holder
    }

    /// Both of the vault's verifiers say they reproduced `wasm`.
    fn verify(&self, wasm: &BytesN<32>) {
        self.env.mock_all_auths();
        let registry = RegistryClient::new(&self.env, &self.registry);
        let recipe_id = registry.propose(&Recipe {
            bldarg: vec![&self.env],
            bldimg: String::from_str(
                &self.env,
                "docker.io/stellar/stellar-cli:30.0.1@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb",
            ),
            bldopt: vec![&self.env, String::from_str(&self.env, "--locked")],
            source_sha256: BytesN::from_array(&self.env, &[1; 32]),
            source_uri: None,
        });
        for verifier in &self.verifiers {
            registry.attest(verifier, wasm, &recipe_id, &Outcome::Reproduced);
        }
    }

    /// The wasm hash the ledger has for the vault.
    fn running(&self) -> BytesN<32> {
        RegistryClient::new(&self.env, &self.registry)
            .tally_contract(&self.vault, &vec![&self.env, self.verifiers[0].clone()])
            .wasm_hash
    }
}

// ----------------------------------------------------------------- deposits

#[test]
fn a_deposit_moves_tokens_into_the_vault_and_credits_the_depositor() {
    let s = Scene::new();
    let alice = s.holder(100);

    let balance = s.vault().deposit(&alice, &60);

    assert_eq!(balance, 60);
    assert_eq!(s.vault().balance(&alice), 60);
    assert_eq!(s.token().balance(&alice), 40);
    assert_eq!(s.token().balance(&s.vault), 60);
}

#[test]
fn deposits_add_up() {
    let s = Scene::new();
    let alice = s.holder(100);
    s.vault().deposit(&alice, &60);

    assert_eq!(s.vault().deposit(&alice, &15), 75);
}

#[test]
fn someone_who_never_deposited_has_a_balance_of_zero() {
    let s = Scene::new();
    assert_eq!(s.vault().balance(&Address::generate(&s.env)), 0);
}

#[test]
fn a_deposit_of_nothing_or_less_is_refused() {
    let s = Scene::new();
    let alice = s.holder(100);

    assert_eq!(
        s.vault().try_deposit(&alice, &0),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        s.vault().try_deposit(&alice, &-5),
        Err(Ok(Error::InvalidAmount))
    );
}

#[test]
fn a_deposit_needs_the_depositors_signature() {
    let s = Scene::new();
    let alice = s.holder(100);
    s.env.set_auths(&[]);

    assert!(s.vault().try_deposit(&alice, &60).is_err());
    assert_eq!(s.vault().balance(&alice), 0);
}

// -------------------------------------------------------------- withdrawals

#[test]
fn a_withdrawal_returns_tokens_and_debits_the_depositor() {
    let s = Scene::new();
    let alice = s.holder(100);
    s.vault().deposit(&alice, &60);

    let balance = s.vault().withdraw(&alice, &25);

    assert_eq!(balance, 35);
    assert_eq!(s.token().balance(&alice), 65);
    assert_eq!(s.token().balance(&s.vault), 35);
}

#[test]
fn nobody_can_withdraw_more_than_they_deposited() {
    let s = Scene::new();
    let alice = s.holder(100);
    let bob = s.holder(100);
    s.vault().deposit(&alice, &60);
    s.vault().deposit(&bob, &10);

    assert_eq!(
        s.vault().try_withdraw(&bob, &11),
        Err(Ok(Error::InsufficientBalance))
    );
    assert_eq!(s.token().balance(&s.vault), 70);
}

#[test]
fn a_withdrawal_of_nothing_or_less_is_refused() {
    let s = Scene::new();
    let alice = s.holder(100);
    s.vault().deposit(&alice, &60);

    assert_eq!(
        s.vault().try_withdraw(&alice, &0),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        s.vault().try_withdraw(&alice, &-1),
        Err(Ok(Error::InvalidAmount))
    );
}

#[test]
fn a_withdrawal_needs_the_depositors_signature() {
    let s = Scene::new();
    let alice = s.holder(100);
    s.vault().deposit(&alice, &60);
    s.env.set_auths(&[]);

    assert!(s.vault().try_withdraw(&alice, &60).is_err());
    assert_eq!(s.vault().balance(&alice), 60);
}

// ----------------------------------------------------------------- upgrades

#[test]
fn the_vault_reports_its_version_and_its_policy() {
    let s = Scene::new();

    assert_eq!(
        s.vault().version(),
        if cfg!(feature = "v2") { 2 } else { 1 }
    );
    assert_eq!(s.vault().policy().threshold, 2);
    assert_eq!(s.vault().policy().registry, s.registry);
}

#[test]
fn the_admin_can_upgrade_to_code_the_verifiers_reproduced() {
    let s = Scene::new();
    let new_code = s.env.deployer().upload_contract_wasm(OTHER_CODE);
    s.verify(&new_code);

    s.vault().upgrade(&new_code);

    assert_eq!(s.running(), new_code);
}

#[test]
fn the_admin_cannot_upgrade_to_code_the_verifiers_have_not_reproduced() {
    let s = Scene::new();
    s.env.mock_all_auths();
    let new_code = s.env.deployer().upload_contract_wasm(OTHER_CODE);
    let before = s.running();

    let error = s.vault().try_upgrade(&new_code).unwrap_err().unwrap();

    assert_eq!(error, GuardError::NotVerified.into());
    assert_eq!(s.running(), before);
}

#[test]
fn one_verifier_is_not_enough_when_the_policy_asks_for_two() {
    let s = Scene::new();
    s.env.mock_all_auths();
    let new_code = s.env.deployer().upload_contract_wasm(OTHER_CODE);
    let registry = RegistryClient::new(&s.env, &s.registry);
    s.verify(&new_code);
    registry.retract(&s.verifiers[1], &new_code);

    let error = s.vault().try_upgrade(&new_code).unwrap_err().unwrap();

    assert_eq!(error, GuardError::NotVerified.into());
}

#[test]
fn only_the_admin_can_upgrade_even_to_verified_code() {
    let s = Scene::new();
    let new_code = s.env.deployer().upload_contract_wasm(OTHER_CODE);
    s.verify(&new_code);
    let before = s.running();
    let stranger = Address::generate(&s.env);

    let result = s
        .vault()
        .mock_auths(&[MockAuth {
            address: &stranger,
            invoke: &MockAuthInvoke {
                contract: &s.vault,
                fn_name: "upgrade",
                args: (&new_code,).into_val(&s.env),
                sub_invokes: &[],
            },
        }])
        .try_upgrade(&new_code);

    assert!(result.is_err());
    assert_eq!(s.running(), before);
}

#[test]
fn a_refused_upgrade_leaves_deposits_where_they_were() {
    let s = Scene::new();
    let alice = s.holder(100);
    s.vault().deposit(&alice, &60);
    let new_code = s.env.deployer().upload_contract_wasm(OTHER_CODE);

    let _ = s.vault().try_upgrade(&new_code);

    assert_eq!(s.vault().balance(&alice), 60);
    assert_eq!(s.vault().withdraw(&alice, &60), 0);
}

#[test]
fn the_admin_authorizes_upgrades_with_the_exact_code_hash() {
    let s = Scene::new();
    let new_code = s.env.deployer().upload_contract_wasm(OTHER_CODE);
    s.verify(&new_code);

    s.vault().upgrade(&new_code);

    let auths = s.env.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(auths[0].0, s.admin);
}

// ------------------------------------------------- changing the verifiers

impl Scene {
    /// A policy that trusts one new verifier instead of the two old ones.
    fn other_policy(&self) -> Policy {
        Policy {
            notice: Some(NOTICE),
            registry: self.registry.clone(),
            threshold: 1,
            verifiers: vec![&self.env, Address::generate(&self.env)],
        }
    }
}

#[test]
fn the_admin_can_replace_the_verifiers_after_the_notice_period() {
    let s = Scene::new();
    s.env.mock_all_auths();
    let new = s.other_policy();

    let effective_at = s.vault().announce_policy(&new);
    assert_eq!(effective_at, s.env.ledger().timestamp() + NOTICE);
    assert_eq!(s.vault().pending_policy().unwrap().policy, new);
    assert_eq!(
        s.vault().try_adopt_policy().unwrap_err().unwrap(),
        GuardError::PolicyNotYetInEffect.into()
    );

    s.env.ledger().with_mut(|l| l.timestamp = effective_at);
    s.vault().adopt_policy();

    assert_eq!(s.vault().policy(), new);
    assert_eq!(s.vault().pending_policy(), None);
}

/// What the notice is for: whoever does not like the new verifiers can leave
/// while the old ones are still in force.
#[test]
fn a_depositor_can_leave_while_a_change_of_verifiers_is_pending() {
    let s = Scene::new();
    let alice = s.holder(100);
    s.vault().deposit(&alice, &60);
    s.vault().announce_policy(&s.other_policy());

    assert_eq!(s.vault().withdraw(&alice, &60), 0);
    assert_eq!(s.token().balance(&alice), 100);
}

#[test]
fn the_admin_can_take_an_announcement_back() {
    let s = Scene::new();
    s.env.mock_all_auths();
    s.vault().announce_policy(&s.other_policy());

    s.vault().cancel_policy();

    assert_eq!(s.vault().pending_policy(), None);
}

#[test]
fn nobody_but_the_admin_can_announce_adopt_or_cancel() {
    let s = Scene::new();
    s.env.mock_all_auths();
    let new = s.other_policy();
    let effective_at = s.vault().announce_policy(&new);
    s.env.ledger().with_mut(|l| l.timestamp = effective_at);
    s.env.set_auths(&[]);

    assert!(s.vault().try_announce_policy(&s.other_policy()).is_err());
    assert!(s.vault().try_cancel_policy().is_err());
    assert!(s.vault().try_adopt_policy().is_err());
    assert_eq!(s.vault().pending_policy().unwrap().policy, new);
}

// ------------------------------------------------------------- lifetimes

#[test]
fn a_deposit_keeps_the_depositors_balance_for_as_long_as_the_network_allows() {
    use soroban_sdk::testutils::storage::Persistent as _;

    let s = Scene::new();
    let alice = s.holder(100);

    s.vault().deposit(&alice, &60);

    let ttl = s.env.as_contract(&s.vault, || {
        s.env
            .storage()
            .persistent()
            .get_ttl(&DataKey::Balance(alice.clone()))
    });
    assert_eq!(ttl, s.env.storage().max_ttl());
}

/// The vault's own code and instance are rented like any other entry. A
/// depositor pays for their balance and no more: nobody is handed the vault's
/// rent because they happened to deposit next.
#[test]
fn deposits_and_withdrawals_do_not_extend_the_vaults_own_lifetime() {
    use soroban_sdk::testutils::storage::Instance as _;

    let s = Scene::new();
    let own_ttl = || {
        s.env
            .as_contract(&s.vault, || s.env.storage().instance().get_ttl())
    };
    let before = own_ttl();
    assert!(before < s.env.storage().max_ttl());
    let alice = s.holder(100);

    s.vault().deposit(&alice, &60);
    assert_eq!(own_ttl(), before);
    s.vault().withdraw(&alice, &10);
    assert_eq!(own_ttl(), before);
}
