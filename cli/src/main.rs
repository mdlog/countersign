//! `stellar countersign`: rebuild a contract from its source the way SEP-58
//! describes, compare, and record the result in the Countersign registry.
//!
//! This file is the commands and their arguments. What touches the outside
//! world is in `chain` (everything on the network, through the `stellar`
//! command, which holds the keys) and in `sandbox` (everything that runs code
//! from a source archive).

mod chain;
mod registry;
mod sandbox;
mod verify;
mod watch;

use chain::Chain;
use clap::{Args, Parser, Subcommand};
use countersign::policy::Policy;
use countersign::recipe::Recipe;
use countersign::{meta, source};
use registry::Registry;
use sandbox::{clean_up, Container, Product};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use verify::{check, Source};

#[derive(Parser)]
#[command(
    name = "stellar-countersign",
    bin_name = "stellar countersign",
    version,
    about = "Rebuild a Stellar contract from its source (SEP-58) and record the result on-chain."
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print the build recipe a wasm records about itself, and the recipe's id.
    Recipe(RecipeArgs),
    /// Build a contract from a source archive in a pinned image, recording the recipe in the wasm.
    Build(BuildArgs),
    /// Rebuild a wasm from its recipe and compare; with --attest, record the result.
    Verify(VerifyArgs),
    /// Show what a contract's own verifiers, or the ones you name, say about it.
    Status(StatusArgs),
    /// Ask verifiers who watch the registry to rebuild a wasm.
    Request(RequestArgs),
    /// Be a verifier: rebuild what contracts run and what authors ask for, and record the results.
    Watch(watch::WatchArgs),
}

/// Which wasm.
#[derive(Args)]
#[group(required = true, multiple = false)]
struct Target {
    /// A wasm file on this machine.
    #[arg(long, value_name = "FILE")]
    wasm: Option<PathBuf>,
    /// The hash of a wasm installed on the network.
    #[arg(long, value_name = "HEX")]
    wasm_hash: Option<String>,
    /// A deployed contract: the wasm it runs right now.
    #[arg(long, value_name = "CONTRACT_ID")]
    contract: Option<String>,
}

impl Target {
    /// The bytes of the wasm.
    fn load(&self, chain: &Chain) -> Result<Vec<u8>, Failure> {
        match (&self.wasm, &self.wasm_hash, &self.contract) {
            (Some(path), ..) => fs::read(path).map_err(|e| format!("{}: {e}", path.display())),
            (_, Some(hash), _) => chain.wasm(hash),
            (_, _, Some(contract)) => chain.wasm_of(contract),
            _ => Err("name a --wasm, a --wasm-hash or a --contract".to_string()),
        }
    }
}

#[derive(Args)]
struct RecipeArgs {
    #[command(flatten)]
    target: Target,
    #[command(flatten)]
    chain: Chain,
}

#[derive(Args)]
struct BuildArgs {
    /// The source archive (.tar.gz, .tgz or .tar) with one top-level directory.
    #[arg(long, value_name = "ARCHIVE")]
    source: PathBuf,
    /// The build image, pinned by digest: registry/name[:tag]@sha256:...
    #[arg(long, value_name = "BLDIMG")]
    image: String,
    /// A flag for `stellar contract build` (repeatable), for example --opt=--locked.
    #[arg(long = "opt", value_name = "FLAG", allow_hyphen_values = true)]
    options: Vec<String>,
    /// Where others can download the archive from; recorded in the wasm.
    #[arg(long, value_name = "URI")]
    source_uri: Option<String>,
    /// Another metadata entry to record, as key=value (repeatable).
    #[arg(long = "meta", value_name = "KEY=VALUE")]
    meta: Vec<String>,
    /// Directory to put the built wasm files in.
    #[arg(long, value_name = "DIR")]
    out_dir: PathBuf,
    #[command(flatten)]
    container: Container,
}

#[derive(Args)]
struct VerifyArgs {
    #[command(flatten)]
    target: Target,
    #[command(flatten)]
    source: Source,
    /// Use this recipe from the registry instead of the one the wasm records.
    #[arg(long, value_name = "HEX", requires = "registry")]
    recipe_id: Option<String>,
    /// The Countersign registry contract.
    #[arg(long, value_name = "CONTRACT_ID")]
    registry: Option<String>,
    /// Record the result in the registry, signed by --source-account.
    #[arg(long, requires = "registry")]
    attest: bool,
    /// The verifier's address, if it is not the address of --source-account.
    #[arg(long, value_name = "ADDRESS")]
    verifier: Option<String>,
    /// When the build writes several wasm files and none matches: the one to
    /// report as what was built, by its path inside the source directory.
    #[arg(long, value_name = "PATH")]
    artifact: Option<PathBuf>,
    #[command(flatten)]
    chain: Chain,
    #[command(flatten)]
    container: Container,
}

#[derive(Args)]
struct StatusArgs {
    /// A deployed contract: the wasm it runs right now. If it stores a guard
    /// policy, that policy is used and nothing else has to be named.
    #[arg(
        long,
        value_name = "CONTRACT_ID",
        conflicts_with = "wasm_hash",
        required_unless_present = "wasm_hash"
    )]
    contract: Option<String>,
    /// The hash of a wasm.
    #[arg(long, value_name = "HEX", requires = "registry")]
    wasm_hash: Option<String>,
    /// The Countersign registry contract, if not the contract's own choice.
    #[arg(long, value_name = "CONTRACT_ID", requires = "verifiers")]
    registry: Option<String>,
    /// A verifier whose statements count (repeatable), if not the contract's
    /// own choice.
    #[arg(long = "verifier", value_name = "ADDRESS", requires = "registry")]
    verifiers: Vec<String>,
    /// How many of them must have reproduced the wasm from one recipe.
    #[arg(long, default_value_t = 1, requires = "registry", value_parser = clap::value_parser!(u32).range(1..))]
    threshold: u32,
    #[command(flatten)]
    chain: Chain,
}

#[derive(Args)]
struct RequestArgs {
    #[command(flatten)]
    target: Target,
    /// The Countersign registry contract.
    #[arg(long, value_name = "CONTRACT_ID")]
    registry: String,
    #[command(flatten)]
    chain: Chain,
}

/// Something went wrong; the text says what.
type Failure = String;

/// The process exit codes.
const DONE: u8 = 0;
/// The check ran and the answer is no: the rebuild differs, or the contract
/// is not verified.
const NO: u8 = 1;
/// The check could not be run.
const FAILED: u8 = 2;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Cmd::Recipe(args) => recipe(args),
        Cmd::Build(args) => build(args),
        Cmd::Verify(args) => verify(args),
        Cmd::Status(args) => status(args),
        Cmd::Request(args) => request(args),
        Cmd::Watch(args) => watch::watch(args),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(failure) => {
            eprintln!("error: {failure}");
            ExitCode::from(FAILED)
        }
    }
}

fn say(line: &str) {
    eprintln!("{line}");
}

fn print_json(value: &serde_json::Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).expect("json prints")
    );
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn work_dir() -> Result<tempfile::TempDir, Failure> {
    tempfile::Builder::new()
        .prefix("countersign-")
        .tempdir()
        .map_err(|e| format!("cannot create a working directory: {e}"))
}

// ---------------------------------------------------------------- commands

fn recipe(args: RecipeArgs) -> Result<u8, Failure> {
    let wasm = args.target.load(&args.chain)?;
    let entries = meta::entries(&wasm).map_err(|e| e.to_string())?;
    let wasm_hash = hex::encode(sha256(&wasm));
    match Recipe::from_meta(&entries).map_err(|e| e.to_string())? {
        Some(recipe) => {
            print_json(&json!({
                "wasm_hash": wasm_hash,
                "recipe_id": hex::encode(recipe.id()),
                "recipe": recipe.to_json(),
            }));
            Ok(DONE)
        }
        None => {
            print_json(&json!({ "wasm_hash": wasm_hash, "recipe_id": null, "recipe": null }));
            say("this wasm records no build recipe (no SEP-58 fields in its metadata)");
            Ok(NO)
        }
    }
}

fn build(args: BuildArgs) -> Result<u8, Failure> {
    let source_sha256 = hex::encode(source::sha256_file(&args.source).map_err(|e| e.to_string())?);
    let recipe = Recipe::new(
        &args.image,
        &[],
        &args.options,
        &source_sha256,
        args.source_uri.as_deref(),
    )
    .map_err(|e| e.to_string())?;

    // What the wasm will record: the recipe, then anything else asked for.
    let mut recorded = vec![("bldimg".to_string(), recipe.bldimg().to_string())];
    recorded.extend(
        recipe
            .bldopt()
            .iter()
            .map(|option| ("bldopt".to_string(), option.clone())),
    );
    if let Some(uri) = recipe.source_uri() {
        recorded.push(("source_uri".to_string(), uri.to_string()));
    }
    recorded.push(("source_sha256".to_string(), source_sha256.clone()));
    for extra in &args.meta {
        let (key, value) = extra
            .split_once('=')
            .ok_or_else(|| format!("--meta takes key=value, not {extra:?}"))?;
        let taken = [
            "bldimg",
            "bldarg",
            "bldopt",
            "source_uri",
            "source_sha256",
            "rsver",
            "rssdkver",
            "cliver",
        ];
        if key.is_empty() || taken.contains(&key) {
            return Err(format!(
                "--meta cannot set {key:?}; that entry is written by the build"
            ));
        }
        recorded.push((key.to_string(), value.to_string()));
    }

    let work = work_dir()?;
    let outcome = sandbox::build(
        &args.container,
        &recipe,
        &recorded,
        &args.source,
        work.path(),
    )
    .and_then(|built| {
        let products: Vec<Product> = built.products;
        if products.is_empty() {
            return Err("the build finished but wrote no wasm file".to_string());
        }
        fs::create_dir_all(&args.out_dir)
            .map_err(|e| format!("{}: {e}", args.out_dir.display()))?;
        let mut written = Vec::new();
        for product in &products {
            let bytes =
                fs::read(&product.file).map_err(|e| format!("{}: {e}", product.file.display()))?;
            // The wasm must say about itself exactly what was asked for.
            let says = meta::entries(&bytes)
                .map_err(|e| e.to_string())
                .and_then(|entries| Recipe::from_meta(&entries).map_err(|e| e.to_string()))?;
            if says.as_ref() != Some(&recipe) {
                return Err(format!(
                    "{} does not record the recipe it was built with",
                    product.path.display()
                ));
            }
            let name = product
                .path
                .file_name()
                .ok_or("a wasm file without a name")?;
            let to = args.out_dir.join(name);
            fs::write(&to, &bytes).map_err(|e| format!("{}: {e}", to.display()))?;
            written.push(
                json!({ "file": to.display().to_string(), "sha256": hex::encode(product.hash) }),
            );
        }
        Ok(written)
    });
    clean_up(&args.container, recipe.bldimg(), work);

    print_json(&json!({
        "recipe_id": hex::encode(recipe.id()),
        "recipe": recipe.to_json(),
        "built": outcome?,
    }));
    Ok(DONE)
}

fn verify(args: VerifyArgs) -> Result<u8, Failure> {
    let wasm = args.target.load(&args.chain)?;
    let recipe = match (&args.recipe_id, &args.registry) {
        (Some(id), Some(registry)) => Registry::new(&args.chain, registry).recipe(id)?,
        _ => verify::recorded_recipe(&wasm)?,
    };
    let checked = check(
        &wasm,
        &recipe,
        &args.source,
        args.artifact.as_deref(),
        &args.container,
    )?;
    let mut report = checked.to_json();

    if args.attest {
        let registry = args
            .registry
            .as_deref()
            .ok_or("--attest needs --registry")?;
        let verifier = match &args.verifier {
            Some(address) => address.clone(),
            None => args.chain.account_address()?,
        };
        match Registry::new(&args.chain, registry).attest(&verifier, &checked) {
            Ok(receipt) => report["attested"] = receipt,
            Err(failure) => {
                print_json(&report);
                return Err(failure);
            }
        }
    }
    print_json(&report);
    Ok(if checked.reproduced() { DONE } else { NO })
}

fn status(args: StatusArgs) -> Result<u8, Failure> {
    // Who to ask, and how many of them must agree: what the caller says, or
    // else what the contract itself has stored.
    let mut pending = None;
    let (policy, from) = match (&args.registry, &args.contract) {
        (Some(registry), _) => (
            Policy {
                notice: None,
                registry: registry.clone(),
                threshold: args.threshold,
                verifiers: args.verifiers.clone(),
            },
            "you named",
        ),
        (None, Some(contract)) => {
            let found = args.chain.contract(contract)?;
            pending = found.pending;
            let policy = found.policy.ok_or(
                "this contract stores no guard policy. Say whom to ask with --registry and --verifier.",
            )?;
            (policy, "in the contract's policy")
        }
        (None, None) => return Err("name a --contract, or a --wasm-hash and a --registry".into()),
    };

    // Reading needs some funded account to simulate as; a verifier will do.
    let chain = args.chain.reading_as(&policy.verifiers);
    let registry = Registry::new(&chain, &policy.registry);
    let (wasm_hash, tally) = match (&args.contract, &args.wasm_hash) {
        (Some(contract), _) => registry.tally_contract(contract, &policy.verifiers)?,
        (None, Some(hash)) => (hash.clone(), registry.tally(hash, &policy.verifiers)?),
        (None, None) => return Err("name a --contract or a --wasm-hash".into()),
    };

    let count = |name: &str| tally[name].as_u64().unwrap_or(0);
    let (confirmations, objections) = (count("confirmations"), count("objections"));
    let threshold = policy.threshold;
    let verified = confirmations >= u64::from(threshold) && objections == 0;
    print_json(&json!({
        "contract": args.contract,
        "wasm_hash": wasm_hash,
        "verified": verified,
        "policy_chosen_by": if args.registry.is_some() { "you" } else { "the contract" },
        "policy": policy.to_json(),
        "pending_policy": pending.as_ref().map(|(effective_at, next)| {
            json!({ "effective_at": effective_at, "policy": next.to_json() })
        }),
        "tally": tally,
    }));

    let named = policy.verifiers.len();
    if verified {
        say(&format!(
            "VERIFIED: {confirmations} of the {named} verifiers {from} reproduced wasm {wasm_hash} from recipe {}; none got anything else from it",
            tally["recipe_id"].as_str().unwrap_or("?")
        ));
    } else if objections > 0 {
        say(&format!(
            "NOT VERIFIED: {objections} of the {named} verifiers {from} built something else from the recipe ({confirmations} reproduced it)"
        ));
    } else {
        say(&format!(
            "NOT VERIFIED: {confirmations} of the {named} verifiers {from} reproduced wasm {wasm_hash}; it takes {threshold}"
        ));
    }
    if args.registry.is_none() {
        say(&format!(
            "NOTE: the contract chose the registry that says so, {}. Only its source shows whether it keeps to its policy. To ask a registry you know, name it with --registry and --verifier.",
            policy.registry
        ));
    }
    if let Some((effective_at, next)) = pending {
        say(&format!(
            "NOTE: another policy has been announced. From ledger time {effective_at} (unix seconds) the contract may switch to it at any moment:"
        ));
        for change in policy.changes(&next) {
            say(&format!("  - {change}"));
        }
    }
    Ok(if verified { DONE } else { NO })
}

fn request(args: RequestArgs) -> Result<u8, Failure> {
    let wasm = args.target.load(&args.chain)?;
    let recipe = verify::recorded_recipe(&wasm)?;
    let wasm_hash = hex::encode(sha256(&wasm));
    if args.target.wasm.is_some() && args.chain.wasm(&wasm_hash).is_err() {
        return Err(format!(
            "wasm {wasm_hash} is not on the network yet, so nobody could fetch it to compare. Put it there first with `stellar contract upload`."
        ));
    }
    if recipe.source_uri().is_none() {
        say("note: the recipe has no source_uri, so verifiers need the source archive from you");
    }
    let author = args.chain.account_address()?;
    let transactions =
        Registry::new(&args.chain, &args.registry).request(&author, &wasm_hash, &recipe)?;
    say(&format!("asked: verifiers who follow {author} will see it"));
    print_json(&json!({
        "wasm_hash": wasm_hash,
        "recipe_id": hex::encode(recipe.id()),
        "author": author,
        "transactions": transactions,
    }));
    Ok(DONE)
}
