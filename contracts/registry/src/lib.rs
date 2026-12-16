//! The Countersign registry contract.
//!
//! It has no constructor, no owner and no way to be upgraded. Everything it
//! stores is either a recipe, which is addressed by the hash of its content,
//! or a statement, which only the verifier it belongs to can write.
#![no_std]

use countersign_interface::{
    ContractTally, Error, Outcome, Recipe, Registry, Statement, Tally, MAX_BLDARG, MAX_BLDOPT,
    MAX_URI_LEN, MAX_VALUE_LEN,
};
use soroban_sdk::xdr::ToXdr;
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, Address, BytesN, Env, String, Vec,
};

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod test;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// A recipe, by its id.
    Recipe(BytesN<32>),
    /// A verifier's statement about a wasm hash.
    Statement(Address, BytesN<32>),
}

/// A recipe was stored for the first time.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Proposed {
    #[topic]
    pub recipe_id: BytesN<32>,
}

/// A verifier recorded or replaced its statement about a wasm.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attested {
    #[topic]
    pub wasm_hash: BytesN<32>,
    #[topic]
    pub verifier: Address,
    pub recipe_id: BytesN<32>,
    pub outcome: Outcome,
}

/// A verifier withdrew its statement about a wasm.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Retracted {
    #[topic]
    pub wasm_hash: BytesN<32>,
    #[topic]
    pub verifier: Address,
}

#[contract]
pub struct RegistryContract;

/// Room for the longest value the registry stores.
const BUFFER: usize = MAX_URI_LEN as usize;

/// Copy a string out of the host so its bytes can be checked.
fn bytes<'a>(value: &String, limit: u32, buffer: &'a mut [u8; BUFFER]) -> Result<&'a [u8], Error> {
    let len = value.len();
    if len > limit {
        return Err(Error::ValueTooLong);
    }
    let slice = &mut buffer[..len as usize];
    value.copy_into_slice(slice);
    Ok(slice)
}

/// Check a recipe against the SEP-58 field rules and the canonical form
/// described on [`Recipe`].
fn check(recipe: &Recipe) -> Result<(), Error> {
    let mut buffer = [0u8; BUFFER];

    if !sep58::is_bldimg(bytes(&recipe.bldimg, MAX_VALUE_LEN, &mut buffer)?) {
        return Err(Error::BadImage);
    }

    if recipe.bldarg.len() > MAX_BLDARG {
        return Err(Error::TooManyEntries);
    }
    let mut spells_out_default = recipe.bldarg.len() == 2;
    for (index, argument) in recipe.bldarg.iter().enumerate() {
        let argument = bytes(&argument, MAX_VALUE_LEN, &mut buffer)?;
        if !sep58::is_bldarg(argument) {
            return Err(Error::BadBuildArgument);
        }
        let default: &[u8] = if index == 0 { b"contract" } else { b"build" };
        spells_out_default &= argument == default;
    }
    if spells_out_default {
        return Err(Error::DefaultArgumentsSpelledOut);
    }

    if recipe.bldopt.len() > MAX_BLDOPT {
        return Err(Error::TooManyEntries);
    }
    let mut previous = [0u8; MAX_VALUE_LEN as usize];
    let mut previous_len = 0;
    for (index, option) in recipe.bldopt.iter().enumerate() {
        let option = bytes(&option, MAX_VALUE_LEN, &mut buffer)?;
        if !sep58::is_bldopt(option) {
            return Err(Error::BadBuildOption);
        }
        if index > 0 && option <= &previous[..previous_len] {
            return Err(Error::OptionsNotSorted);
        }
        previous[..option.len()].copy_from_slice(option);
        previous_len = option.len();
    }

    if let Some(uri) = &recipe.source_uri {
        if !sep58::is_source_uri(bytes(uri, MAX_URI_LEN, &mut buffer)?) {
            return Err(Error::BadSourceUri);
        }
    }
    Ok(())
}

/// The id of a recipe: the SHA-256 of its XDR encoding.
fn id_of(env: &Env, recipe: &Recipe) -> BytesN<32> {
    env.crypto().sha256(&recipe.clone().to_xdr(env)).to_bytes()
}

/// Extend an entry to the longest lifetime the network allows.
fn keep_alive(env: &Env, key: &DataKey) {
    let longest = env.storage().max_ttl();
    env.storage().persistent().extend_ttl(key, longest, longest);
}

/// Extend the contract itself, so the registry outlives its quiet periods.
fn keep_registry_alive(env: &Env) {
    let longest = env.storage().max_ttl();
    env.storage().instance().extend_ttl(longest, longest);
}

#[contractimpl]
impl Registry for RegistryContract {
    fn recipe_id(env: Env, recipe: Recipe) -> Result<BytesN<32>, Error> {
        check(&recipe)?;
        Ok(id_of(&env, &recipe))
    }

    fn propose(env: Env, recipe: Recipe) -> Result<BytesN<32>, Error> {
        check(&recipe)?;
        let recipe_id = id_of(&env, &recipe);
        let key = DataKey::Recipe(recipe_id.clone());
        if !env.storage().persistent().has(&key) {
            env.storage().persistent().set(&key, &recipe);
            Proposed { recipe_id: recipe_id.clone() }.publish(&env);
        }
        keep_alive(&env, &key);
        keep_registry_alive(&env);
        Ok(recipe_id)
    }

    fn recipe(env: Env, recipe_id: BytesN<32>) -> Option<Recipe> {
        env.storage().persistent().get(&DataKey::Recipe(recipe_id))
    }

    fn attest(
        env: Env,
        verifier: Address,
        wasm_hash: BytesN<32>,
        recipe_id: BytesN<32>,
        outcome: Outcome,
    ) -> Result<(), Error> {
        verifier.require_auth();

        let recipe_key = DataKey::Recipe(recipe_id.clone());
        if !env.storage().persistent().has(&recipe_key) {
            return Err(Error::UnknownRecipe);
        }
        if outcome == Outcome::Mismatch(wasm_hash.clone()) {
            return Err(Error::ContradictoryOutcome);
        }

        let key = DataKey::Statement(verifier.clone(), wasm_hash.clone());
        let statement = Statement {
            recipe_id: recipe_id.clone(),
            outcome: outcome.clone(),
            ledger: env.ledger().sequence(),
        };
        env.storage().persistent().set(&key, &statement);
        keep_alive(&env, &key);
        keep_alive(&env, &recipe_key);
        keep_registry_alive(&env);

        Attested { wasm_hash, verifier, recipe_id, outcome }.publish(&env);
        Ok(())
    }

    fn retract(env: Env, verifier: Address, wasm_hash: BytesN<32>) -> Result<(), Error> {
        verifier.require_auth();

        let key = DataKey::Statement(verifier.clone(), wasm_hash.clone());
        if !env.storage().persistent().has(&key) {
            return Err(Error::NoStatement);
        }
        env.storage().persistent().remove(&key);
        keep_registry_alive(&env);

        Retracted { wasm_hash, verifier }.publish(&env);
        Ok(())
    }

    fn statement(env: Env, verifier: Address, wasm_hash: BytesN<32>) -> Option<Statement> {
        env.storage().persistent().get(&DataKey::Statement(verifier, wasm_hash))
    }

    fn renew(env: Env, verifier: Address, wasm_hash: BytesN<32>) -> Result<(), Error> {
        let key = DataKey::Statement(verifier, wasm_hash);
        let statement: Statement =
            env.storage().persistent().get(&key).ok_or(Error::NoStatement)?;
        keep_alive(&env, &key);
        keep_alive(&env, &DataKey::Recipe(statement.recipe_id));
        keep_registry_alive(&env);
        Ok(())
    }

    fn tally(_env: Env, _wasm_hash: BytesN<32>, _verifiers: Vec<Address>) -> Result<Tally, Error> {
        unimplemented!()
    }

    fn tally_contract(
        _env: Env,
        _contract: Address,
        _verifiers: Vec<Address>,
    ) -> Result<ContractTally, Error> {
        unimplemented!()
    }
}
