mod contracts;
mod recipes;
mod statements;
mod tally;

use countersign_interface::{Recipe, RegistryClient};
use soroban_sdk::testutils::EnvTestConfig;
use soroban_sdk::{vec, Address, BytesN, Env, String};

use crate::RegistryContract;

pub const IMAGE: &str = "docker.io/stellar/stellar-cli:30.0.1@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb";
pub const URI: &str = "https://example.com/vault-v1.0.0.tar.gz";

pub fn text(env: &Env, value: &str) -> String {
    String::from_str(env, value)
}

pub fn hash(env: &Env, byte: u8) -> BytesN<32> {
    BytesN::from_array(env, &[byte; 32])
}

/// A well-formed recipe. `source` picks the source archive, so different
/// values give different recipes.
pub fn recipe(env: &Env, source: u8) -> Recipe {
    Recipe {
        bldarg: vec![env],
        bldimg: text(env, IMAGE),
        bldopt: vec![env, text(env, "--locked"), text(env, "--package=vault")],
        source_sha256: hash(env, source),
        source_uri: Some(text(env, URI)),
    }
}

pub struct Fixture {
    pub env: Env,
    pub id: Address,
}

impl Fixture {
    pub fn new() -> Self {
        // The SDK would otherwise write a snapshot file per test into the
        // repository, and one per case for the property tests.
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        let id = env.register(RegistryContract, ());
        Fixture { env, id }
    }

    pub fn client(&self) -> RegistryClient<'_> {
        RegistryClient::new(&self.env, &self.id)
    }
}
