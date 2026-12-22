//! Types and client for the Countersign registry.
//!
//! The registry records two things. A *recipe* is the set of SEP-58 fields
//! that say how to rebuild a contract from source. A *statement* is what one
//! verifier found when it followed a recipe: the build either reproduced a
//! given wasm byte for byte, or it did not.
//!
//! The registry has no owner, no allowlist of verifiers and no opinion about
//! who to trust. It answers one question: of the verifiers you name, how many
//! currently say that a wasm was reproduced from the same source?
#![no_std]

use soroban_sdk::{contractclient, contracterror, contracttype, Address, BytesN, Env, String, Vec};

/// Most verifiers one tally may name.
pub const MAX_VERIFIERS: u32 = 16;
/// Most `bldarg` entries in a recipe.
pub const MAX_BLDARG: u32 = 16;
/// Most `bldopt` entries in a recipe.
pub const MAX_BLDOPT: u32 = 32;
/// Longest `bldimg`, `bldarg` or `bldopt` value, in bytes.
pub const MAX_VALUE_LEN: u32 = 256;
/// Longest `source_uri`, in bytes.
pub const MAX_URI_LEN: u32 = 512;

/// How to rebuild a contract: the SEP-58 fields, under their SEP-58 names.
///
/// A recipe is stored in one canonical form so that the same build always has
/// the same id:
///
/// - `bldopt` is sorted in ascending byte order with no repeats. SEP-58 says
///   the order of `bldopt` entries is not significant.
/// - `bldarg` is empty when the build command is the default `contract build`.
///   SEP-58 says that is what an absent `bldarg` means.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recipe {
    /// Leading arguments of the build command, in order.
    pub bldarg: Vec<String>,
    /// Container image pinned by digest.
    pub bldimg: String,
    /// Trailing flags of the build command.
    pub bldopt: Vec<String>,
    /// SHA-256 of the source archive.
    pub source_sha256: BytesN<32>,
    /// Where the source archive can be downloaded, if anywhere public.
    pub source_uri: Option<String>,
}

/// What a verifier found when it followed a recipe.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// The build produced exactly the wasm the statement is about.
    Reproduced,
    /// The build produced a different wasm, with this hash.
    Mismatch(BytesN<32>),
}

/// One verifier's current statement about one wasm.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Statement {
    /// The recipe the verifier followed.
    pub recipe_id: BytesN<32>,
    pub outcome: Outcome,
    /// Ledger sequence at which the statement was recorded.
    pub ledger: u32,
}

/// What a named set of verifiers currently says about one wasm.
///
/// `confirmations + objections + silent` is always the number of verifiers
/// named.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tally {
    /// The recipe the counts are about, or `None` if no named verifier has
    /// said anything about this wasm.
    ///
    /// When named verifiers spoke about different recipes, this is the recipe
    /// that comes closest to an unopposed quorum: one with no objections is
    /// preferred, then the one with more confirmations, then the smaller id.
    /// A recipe that only drew objections is still reported when there is
    /// nothing better, so that objections are never counted as silence.
    pub recipe_id: Option<BytesN<32>>,
    /// Named verifiers that reproduced the wasm from `recipe_id`.
    pub confirmations: u32,
    /// Named verifiers that followed `recipe_id` and got a different wasm.
    pub objections: u32,
    /// Named verifiers that said nothing about `recipe_id`.
    pub silent: u32,
}

/// A tally for the wasm a contract is running right now.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContractTally {
    /// The wasm hash the registry read from the ledger for the contract.
    pub wasm_hash: BytesN<32>,
    pub tally: Tally,
}

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    /// `bldimg` is not a digest-pinned image reference with a registry host.
    BadImage = 1,
    /// A `bldarg` entry is empty or not a single line of printable ASCII.
    BadBuildArgument = 2,
    /// A `bldopt` entry is not one long flag such as `--locked` or `--a=b`.
    BadBuildOption = 3,
    /// `source_uri` is not a scheme, a colon, and a value without whitespace.
    BadSourceUri = 4,
    /// `bldarg` spells out the default `contract`, `build`; leave it empty.
    DefaultArgumentsSpelledOut = 5,
    /// `bldopt` is not in ascending byte order, or repeats an entry.
    OptionsNotSorted = 6,
    /// A value is longer than the registry stores.
    ValueTooLong = 7,
    /// `bldarg` or `bldopt` has more entries than the registry stores.
    TooManyEntries = 8,
    /// No recipe with this id has been proposed.
    UnknownRecipe = 9,
    /// A mismatch was reported with the very hash it claims not to match.
    ContradictoryOutcome = 10,
    /// The verifier has no statement about this wasm.
    NoStatement = 11,
    /// A tally must name at least one verifier.
    NoVerifiers = 12,
    /// A tally names more verifiers than `MAX_VERIFIERS`.
    TooManyVerifiers = 13,
    /// A tally names the same verifier twice.
    DuplicateVerifier = 14,
    /// The address is not a contract running wasm.
    NotAWasmContract = 15,
}

#[contractclient(name = "RegistryClient")]
pub trait Registry {
    /// The id a recipe would have, without storing it.
    fn recipe_id(env: Env, recipe: Recipe) -> Result<BytesN<32>, Error>;

    /// Store a recipe and return its id. Anyone may call this. Proposing a
    /// recipe that is already stored changes nothing.
    fn propose(env: Env, recipe: Recipe) -> Result<BytesN<32>, Error>;

    /// A stored recipe.
    fn recipe(env: Env, recipe_id: BytesN<32>) -> Option<Recipe>;

    /// Record what `verifier` found when it followed a recipe for `wasm_hash`.
    /// Replaces the verifier's earlier statement about that wasm, if any.
    fn attest(
        env: Env,
        verifier: Address,
        wasm_hash: BytesN<32>,
        recipe_id: BytesN<32>,
        outcome: Outcome,
    ) -> Result<(), Error>;

    /// Ask verifiers to follow a recipe for `wasm_hash`. This stores nothing
    /// and says nothing about the wasm; it publishes an event that verifiers
    /// can listen for. The author signs, so a verifier can choose whose
    /// requests to spend a build on.
    fn request(
        env: Env,
        author: Address,
        wasm_hash: BytesN<32>,
        recipe_id: BytesN<32>,
    ) -> Result<(), Error>;

    /// Withdraw `verifier`'s statement about `wasm_hash`.
    fn retract(env: Env, verifier: Address, wasm_hash: BytesN<32>) -> Result<(), Error>;

    /// `verifier`'s current statement about `wasm_hash`.
    fn statement(env: Env, verifier: Address, wasm_hash: BytesN<32>) -> Option<Statement>;

    /// Keep a statement and its recipe alive for the longest the network
    /// allows. Anyone may call this. A statement nobody renews is archived,
    /// not erased: reading it costs a restore, and it says what it said.
    fn renew(env: Env, verifier: Address, wasm_hash: BytesN<32>) -> Result<(), Error>;

    /// What the named verifiers currently say about `wasm_hash`.
    fn tally(env: Env, wasm_hash: BytesN<32>, verifiers: Vec<Address>) -> Result<Tally, Error>;

    /// What the named verifiers currently say about the wasm `contract` is
    /// running. The registry reads the wasm hash from the ledger itself.
    fn tally_contract(
        env: Env,
        contract: Address,
        verifiers: Vec<Address>,
    ) -> Result<ContractTally, Error>;
}
