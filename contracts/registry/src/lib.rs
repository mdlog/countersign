//! The Countersign registry contract.
//!
//! It has no constructor, no owner and no way to be upgraded. Everything it
//! stores is either a recipe, which is addressed by the hash of its content,
//! or a statement, which only the verifier it belongs to can write.
#![no_std]

use countersign_interface::{
    ContractTally, Error, Outcome, Recipe, Registry, Statement, Tally, MAX_BLDARG, MAX_BLDOPT,
    MAX_URI_LEN, MAX_VALUE_LEN, MAX_VERIFIERS,
};
use soroban_sdk::xdr::ToXdr;
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, Address, BytesN, Env, Executable, String,
    Vec,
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

/// Someone asked verifiers to follow a recipe for a wasm.
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Requested {
    #[topic]
    pub wasm_hash: BytesN<32>,
    #[topic]
    pub author: Address,
    pub recipe_id: BytesN<32>,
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

/// Count what the named verifiers currently say about a wasm.
fn count(env: &Env, wasm_hash: &BytesN<32>, verifiers: &Vec<Address>) -> Result<Tally, Error> {
    if verifiers.is_empty() {
        return Err(Error::NoVerifiers);
    }
    if verifiers.len() > MAX_VERIFIERS {
        return Err(Error::TooManyVerifiers);
    }

    // One read per named verifier. A verifier named twice would be counted
    // twice, so that is refused.
    let named = verifiers.len() as usize;
    let mut said: [Option<Statement>; MAX_VERIFIERS as usize] =
        [const { None }; MAX_VERIFIERS as usize];
    for (index, verifier) in verifiers.iter().enumerate() {
        if verifiers
            .iter()
            .take(index)
            .any(|earlier| earlier == verifier)
        {
            return Err(Error::DuplicateVerifier);
        }
        said[index] = env
            .storage()
            .persistent()
            .get(&DataKey::Statement(verifier, wasm_hash.clone()));
    }
    let said = &said[..named];

    // Every recipe a named verifier has spoken about is a candidate, whether
    // they reproduced the wasm from it or not. Report the one closest to an
    // unopposed quorum.
    let mut best: Option<(BytesN<32>, u32, u32)> = None;
    for (index, statement) in said.iter().enumerate() {
        let Some(Statement { recipe_id, .. }) = statement else {
            continue;
        };
        if said[..index]
            .iter()
            .flatten()
            .any(|earlier| earlier.recipe_id == *recipe_id)
        {
            continue; // this recipe has been counted already
        }

        let (mut confirmations, mut objections) = (0u32, 0u32);
        for other in said
            .iter()
            .flatten()
            .filter(|other| other.recipe_id == *recipe_id)
        {
            match other.outcome {
                Outcome::Reproduced => confirmations += 1,
                Outcome::Mismatch(_) => objections += 1,
            }
        }

        let better = match &best {
            None => true,
            Some((best_id, best_confirmations, best_objections)) => {
                let rank = (objections == 0, confirmations);
                let best_rank = (*best_objections == 0, *best_confirmations);
                rank > best_rank || (rank == best_rank && recipe_id < best_id)
            }
        };
        if better {
            best = Some((recipe_id.clone(), confirmations, objections));
        }
    }

    let total = named as u32;
    Ok(match best {
        None => Tally {
            recipe_id: None,
            confirmations: 0,
            objections: 0,
            silent: total,
        },
        Some((recipe_id, confirmations, objections)) => Tally {
            recipe_id: Some(recipe_id),
            confirmations,
            objections,
            silent: total - confirmations - objections,
        },
    })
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
            Proposed {
                recipe_id: recipe_id.clone(),
            }
            .publish(&env);
        }
        keep_alive(&env, &key);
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

        Attested {
            wasm_hash,
            verifier,
            recipe_id,
            outcome,
        }
        .publish(&env);
        Ok(())
    }

    fn request(
        env: Env,
        author: Address,
        wasm_hash: BytesN<32>,
        recipe_id: BytesN<32>,
    ) -> Result<(), Error> {
        author.require_auth();
        if !env
            .storage()
            .persistent()
            .has(&DataKey::Recipe(recipe_id.clone()))
        {
            return Err(Error::UnknownRecipe);
        }
        Requested {
            wasm_hash,
            author,
            recipe_id,
        }
        .publish(&env);
        Ok(())
    }

    fn retract(env: Env, verifier: Address, wasm_hash: BytesN<32>) -> Result<(), Error> {
        verifier.require_auth();

        let key = DataKey::Statement(verifier.clone(), wasm_hash.clone());
        if !env.storage().persistent().has(&key) {
            return Err(Error::NoStatement);
        }
        env.storage().persistent().remove(&key);

        Retracted {
            wasm_hash,
            verifier,
        }
        .publish(&env);
        Ok(())
    }

    fn statement(env: Env, verifier: Address, wasm_hash: BytesN<32>) -> Option<Statement> {
        env.storage()
            .persistent()
            .get(&DataKey::Statement(verifier, wasm_hash))
    }

    fn renew(env: Env, verifier: Address, wasm_hash: BytesN<32>) -> Result<(), Error> {
        let key = DataKey::Statement(verifier, wasm_hash);
        let statement: Statement = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(Error::NoStatement)?;
        keep_alive(&env, &key);
        keep_alive(&env, &DataKey::Recipe(statement.recipe_id));
        Ok(())
    }

    fn tally(env: Env, wasm_hash: BytesN<32>, verifiers: Vec<Address>) -> Result<Tally, Error> {
        count(&env, &wasm_hash, &verifiers)
    }

    fn tally_contract(
        env: Env,
        contract: Address,
        verifiers: Vec<Address>,
    ) -> Result<ContractTally, Error> {
        // The caller names the contract, never the hash: the registry asks
        // the ledger what the contract is running at this moment.
        let Some(Executable::Wasm(wasm_hash)) = contract.executable() else {
            return Err(Error::NotAWasmContract);
        };
        let tally = count(&env, &wasm_hash, &verifiers)?;
        Ok(ContractTally { wasm_hash, tally })
    }
}
