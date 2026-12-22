use countersign_guard::{GuardError, Policy};
use countersign_interface::{Outcome, Recipe, RegistryClient};
use countersign_registry::RegistryContract;
use soroban_sdk::testutils::{Address as _, EnvTestConfig};
use soroban_sdk::{vec, Address, BytesN, Env, Error, String};

use crate::{Token, TokenClient};

const NEW_CODE: &[u8] = include_bytes!("../../../fixtures/probe_v2.wasm");

struct Scene {
    env: Env,
    registry: Address,
    token: Address,
    manager: Address,
    verifiers: [Address; 2],
    new_code: BytesN<32>,
}

impl Scene {
    fn new() -> Self {
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        env.mock_all_auths();
        let [admin, manager] = [Address::generate(&env), Address::generate(&env)];
        let verifiers = [Address::generate(&env), Address::generate(&env)];
        let registry = env.register(RegistryContract, ());
        let policy = Policy {
            notice: Some(7 * 24 * 60 * 60),
            registry: registry.clone(),
            threshold: 2,
            verifiers: vec![&env, verifiers[0].clone(), verifiers[1].clone()],
        };
        let token = env.register(Token, (&admin, &manager, 1_000_i128, &policy));
        let new_code = env.deployer().upload_contract_wasm(NEW_CODE);
        Scene {
            env,
            registry,
            token,
            manager,
            verifiers,
            new_code,
        }
    }

    fn token(&self) -> TokenClient<'_> {
        TokenClient::new(&self.env, &self.token)
    }

    fn says(&self, verifier: &Address, outcome: Outcome) {
        let registry = RegistryClient::new(&self.env, &self.registry);
        let recipe_id = registry.propose(&Recipe {
            bldarg: vec![&self.env],
            bldimg: String::from_str(
                &self.env,
                "docker.io/stellar/stellar-cli:30.0.1@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb",
            ),
            bldopt: vec![&self.env],
            source_sha256: BytesN::from_array(&self.env, &[1; 32]),
            source_uri: None,
        });
        registry.attest(verifier, &self.new_code, &recipe_id, &outcome);
    }

    fn upgrade_error(&self, operator: &Address) -> Error {
        self.token()
            .try_upgrade(&self.new_code, operator)
            .unwrap_err()
            .unwrap()
    }
}

#[test]
fn the_manager_cannot_install_code_that_too_few_verifiers_reproduced() {
    let s = Scene::new();
    assert_eq!(s.upgrade_error(&s.manager), GuardError::NotVerified.into());

    s.says(&s.verifiers[0], Outcome::Reproduced);
    assert_eq!(s.upgrade_error(&s.manager), GuardError::NotVerified.into());
}

#[test]
fn code_every_verifier_reproduced_is_installed() {
    let s = Scene::new();
    for verifier in &s.verifiers {
        s.says(verifier, Outcome::Reproduced);
    }

    s.token().upgrade(&s.new_code, &s.manager);

    let running = RegistryClient::new(&s.env, &s.registry)
        .tally_contract(&s.token, &vec![&s.env, s.verifiers[0].clone()])
        .wasm_hash;
    assert_eq!(running, s.new_code);
}

/// The guard adds to OpenZeppelin's roles and does not replace them.
#[test]
fn reproduced_code_still_needs_someone_with_the_role() {
    let s = Scene::new();
    for verifier in &s.verifiers {
        s.says(verifier, Outcome::Reproduced);
    }

    let error = s.upgrade_error(&Address::generate(&s.env));

    assert_eq!(
        error,
        stellar_access::access_control::AccessControlError::Unauthorized.into()
    );
}

#[test]
fn it_is_still_an_ordinary_token() {
    let s = Scene::new();
    assert_eq!(s.token().symbol(), String::from_str(&s.env, "EXMPL"));
    assert_eq!(s.token().decimals(), 7);
}
