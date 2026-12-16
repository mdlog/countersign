//! `stellar countersign`: rebuild a contract from its source the way SEP-58
//! describes, compare, and record the result in the Countersign registry.
//!
//! This file is the part that touches the outside world. It never handles a
//! key: everything on the network goes through the `stellar` command, and
//! every build runs in a container.

use clap::{Args, Parser, Subcommand};
use countersign::recipe::Recipe;
use countersign::{image, meta, replay, source};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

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
    /// Show what the verifiers you name say about a contract or a wasm.
    Status(StatusArgs),
}

/// Where the Stellar CLI should look, and who it should act as.
#[derive(Args, Clone)]
struct Chain {
    /// Network, by the name the Stellar CLI knows it (for example `testnet`).
    #[arg(long)]
    network: Option<String>,
    /// RPC server, instead of a named network.
    #[arg(long)]
    rpc_url: Option<String>,
    /// Network passphrase, with --rpc-url.
    #[arg(long)]
    network_passphrase: Option<String>,
    /// Identity (or, for reading, any funded address) the Stellar CLI acts as.
    #[arg(long)]
    source_account: Option<String>,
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

#[derive(Args)]
struct Container {
    /// Program that runs containers.
    #[arg(long, env = "COUNTERSIGN_DOCKER", default_value = "docker")]
    docker: String,
    /// Also accept build images from this repository (repeatable).
    /// Without it only docker.io/stellar/stellar-cli is accepted.
    #[arg(long = "allow-image-source", value_name = "REPOSITORY")]
    allow: Vec<String>,
    /// Keep the directory the build ran in, and print where it is.
    #[arg(long)]
    keep: bool,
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
    /// The source archive, if you already have it. Otherwise it is downloaded
    /// from the recipe's source_uri (https only).
    #[arg(long, value_name = "ARCHIVE")]
    source: Option<PathBuf>,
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
    /// The Countersign registry contract.
    #[arg(long, value_name = "CONTRACT_ID")]
    registry: String,
    /// A deployed contract: the wasm it runs right now.
    #[arg(
        long,
        value_name = "CONTRACT_ID",
        conflicts_with = "wasm_hash",
        required_unless_present = "wasm_hash"
    )]
    contract: Option<String>,
    /// The hash of a wasm.
    #[arg(long, value_name = "HEX")]
    wasm_hash: Option<String>,
    /// A verifier whose statements count (repeatable).
    #[arg(long = "verifier", value_name = "ADDRESS", required = true)]
    verifiers: Vec<String>,
    /// How many of them must have reproduced the wasm from one recipe.
    #[arg(long, default_value_t = 1)]
    threshold: u32,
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

fn is_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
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

// ------------------------------------------------------------- stellar cli

impl Chain {
    fn flags(&self, with_account: bool) -> Vec<String> {
        let mut flags = Vec::new();
        for (name, value) in [
            ("--network", &self.network),
            ("--rpc-url", &self.rpc_url),
            ("--network-passphrase", &self.network_passphrase),
        ] {
            if let Some(value) = value {
                flags.push(name.to_string());
                flags.push(value.clone());
            }
        }
        if with_account {
            if let Some(account) = &self.source_account {
                flags.push("--source-account".to_string());
                flags.push(account.clone());
            }
        }
        flags
    }

    /// The same network, read as `account`.
    fn reading_as(&self, account: &str) -> Chain {
        let mut chain = self.clone();
        if chain.source_account.is_none() {
            chain.source_account = Some(account.to_string());
        }
        chain
    }
}

/// What a run of the `stellar` command gave back.
struct Ran {
    stdout: String,
    stderr: String,
}

impl Ran {
    /// The hash of the transaction the command sent, if it printed one.
    fn transaction(&self) -> Option<String> {
        for marker in ["/tx/", "Signing transaction: "] {
            if let Some(at) = self.stderr.rfind(marker) {
                let candidate: String = self.stderr[at + marker.len()..].chars().take(64).collect();
                if is_hash(&candidate) {
                    return Some(candidate);
                }
            }
        }
        None
    }
}

fn stellar(arguments: &[String]) -> Result<Ran, Failure> {
    let output = Command::new("stellar")
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run the `stellar` command: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        let shown: Vec<&str> = arguments.iter().take(3).map(String::as_str).collect();
        return Err(format!(
            "`stellar {} ...` failed:\n{stderr}\n{stdout}",
            shown.join(" ")
        ));
    }
    Ok(Ran { stdout, stderr })
}

/// Call a contract function. With `send`, the call is signed and submitted.
fn invoke(
    chain: &Chain,
    contract: &str,
    send: bool,
    function: &str,
    arguments: &[(&str, String)],
) -> Result<Ran, Failure> {
    let mut all = vec![
        "contract".to_string(),
        "invoke".to_string(),
        "--id".to_string(),
        contract.to_string(),
    ];
    all.extend(chain.flags(true));
    if send {
        all.push("--send=yes".to_string());
    }
    all.push("--".to_string());
    all.push(function.to_string());
    for (name, value) in arguments {
        all.push(format!("--{name}"));
        all.push(value.clone());
    }
    stellar(&all).map_err(|failure| format!("calling `{function}` on {contract}: {failure}"))
}

fn parsed(ran: &Ran, what: &str) -> Result<serde_json::Value, Failure> {
    serde_json::from_str(&ran.stdout).map_err(|e| {
        format!(
            "the Stellar CLI's answer to `{what}` is not JSON ({e}): {}",
            ran.stdout
        )
    })
}

/// The bytes of the wasm the arguments point at.
fn load(target: &Target, chain: &Chain) -> Result<Vec<u8>, Failure> {
    if let Some(path) = &target.wasm {
        return fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    }
    let dir = work_dir()?;
    let file = dir.path().join("fetched.wasm");
    let mut arguments = vec!["contract".to_string(), "fetch".to_string()];
    if let Some(hash) = &target.wasm_hash {
        if !is_hash(hash) {
            return Err(format!(
                "{hash:?} is not a wasm hash (64 lowercase hex digits)"
            ));
        }
        arguments.extend(["--wasm-hash".to_string(), hash.clone()]);
    } else if let Some(contract) = &target.contract {
        arguments.extend(["--id".to_string(), contract.clone()]);
    }
    arguments.extend(chain.flags(false));
    arguments.extend(["--out-file".to_string(), file.display().to_string()]);
    stellar(&arguments)?;
    let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    if let Some(hash) = &target.wasm_hash {
        if hex::encode(sha256(&bytes)) != *hash {
            return Err(format!(
                "the network returned a wasm whose hash is not {hash}"
            ));
        }
    }
    Ok(bytes)
}

// ---------------------------------------------------------------- building

/// One wasm file a build wrote.
struct Product {
    /// Its path inside the source directory.
    path: PathBuf,
    /// Where it is on this machine.
    file: PathBuf,
    hash: [u8; 32],
}

/// The Rust toolchain the image uses by default, so that it can be pinned
/// for the build (SEP-58, appendix A).
fn toolchain(container: &Container, bldimg: &str) -> Option<String> {
    let output = Command::new(&container.docker)
        .args(["run", "--rm", "--entrypoint", "rustup", bldimg, "default"])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let name = text.split_whitespace().next()?;
    let plain = name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    plain.then(|| name.to_string())
}

/// Check the archive, unpack it into `work`, run the recipe's build in its
/// image, and return the wasm files the build wrote.
fn run_build(
    container: &Container,
    recipe: &Recipe,
    recorded: &[(String, String)],
    archive: &Path,
    work: &Path,
) -> Result<Vec<Product>, Failure> {
    if !recipe.uses_default_command() {
        return Err(format!(
            "this recipe runs `{}`; this tool only replays `stellar contract build`",
            recipe.bldarg().join(" ")
        ));
    }
    let mut sources: Vec<String> = image::DEFAULT_SOURCES
        .iter()
        .map(|s| s.to_string())
        .collect();
    sources.extend(container.allow.iter().cloned());
    if !image::allowed(recipe.bldimg(), &sources) {
        return Err(format!(
            "the build image {} is not from a repository you accept ({}); add --allow-image-source {} only if you trust it to build honestly",
            recipe.bldimg(),
            sources.join(", "),
            image::repository(recipe.bldimg())
        ));
    }

    source::check_hash(archive, recipe.source_sha256()).map_err(|e| e.to_string())?;
    let top = source::unpack(archive, work).map_err(|e| e.to_string())?;
    let before = source::wasm_files(&top).map_err(|e| e.to_string())?;

    say(&format!("building in {}", recipe.bldimg()));
    let toolchain = toolchain(container, recipe.bldimg());

    // A build that finds its output or bookkeeping directory already there
    // reuses what is in it instead of compiling. So ask the image's cargo
    // where this build writes, and refuse if that came with the archive.
    let asked = Command::new(&container.docker)
        .args(replay::metadata_arguments(
            recipe,
            &top,
            toolchain.as_deref(),
        ))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run `{}`: {e}", container.docker))?;
    if !asked.status.success() {
        return Err(format!(
            "cargo in the build image cannot read this source:\n{}",
            String::from_utf8_lossy(&asked.stderr).trim()
        ));
    }
    for directory in replay::cargo_directories(&String::from_utf8_lossy(&asked.stdout))? {
        if fs::symlink_metadata(top.join(&directory)).is_ok() {
            return Err(format!(
                "the source archive already contains the directory the build writes to ({}), so a build from it would not be a build from source",
                if directory.as_os_str().is_empty() { Path::new(".") } else { &directory }.display()
            ));
        }
    }

    let arguments = replay::docker_arguments(
        recipe,
        &top,
        toolchain.as_deref(),
        &replay::build_arguments(recipe, recorded),
    );
    say(&format!("$ {} {}", container.docker, arguments.join(" ")));
    let status = Command::new(&container.docker)
        .args(&arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::from(std::io::stderr()))
        .stderr(Stdio::inherit())
        .status()
        .map_err(|e| format!("cannot run `{}`: {e}", container.docker))?;
    if !status.success() {
        return Err(format!(
            "the build did not finish ({status}). That says nothing about the wasm, so there is no result to record."
        ));
    }

    // Of the wasm files the build wrote, the results are the ones the
    // Stellar CLI finished; cargo's own copies are not.
    let after = source::wasm_files(&top).map_err(|e| e.to_string())?;
    let mut products = Vec::new();
    for (path, hash) in source::produced(&before, &after) {
        let file = top.join(&path);
        let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        if meta::entries(&bytes).is_ok_and(|entries| replay::written_by_the_cli(&entries)) {
            products.push(Product { path, file, hash });
        }
    }
    Ok(products)
}

/// Remove the working directory. A container that runs as root leaves files
/// this user cannot delete; those are removed from inside a container.
fn clean_up(container: &Container, bldimg: &str, dir: tempfile::TempDir) {
    if container.keep {
        say(&format!("kept: {}", dir.keep().display()));
        return;
    }
    let path = dir.path().to_path_buf();
    if dir.close().is_ok() {
        return;
    }
    let mount = format!("{}:/work", path.display());
    let _ = Command::new(&container.docker)
        .args([
            "run",
            "--rm",
            "--volume",
            &mount,
            "--entrypoint",
            "find",
            bldimg,
            "/work",
            "-mindepth",
            "1",
            "-delete",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if fs::remove_dir_all(&path).is_err() && path.exists() {
        say(&format!("note: could not remove {}", path.display()));
    }
}

fn products_json(products: &[Product]) -> serde_json::Value {
    products
        .iter()
        .map(|p| json!({ "path": p.path.display().to_string(), "sha256": hex::encode(p.hash) }))
        .collect()
}

// ---------------------------------------------------------------- commands

fn recipe(args: RecipeArgs) -> Result<u8, Failure> {
    let wasm = load(&args.target, &args.chain)?;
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
    let outcome = run_build(
        &args.container,
        &recipe,
        &recorded,
        &args.source,
        work.path(),
    )
    .and_then(|products| {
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

/// Download the archive a recipe points at. Only https, only to `dir`.
fn download(uri: &str, dir: &Path) -> Result<PathBuf, Failure> {
    if !uri.starts_with("https://") {
        return Err(format!(
            "the recipe's source_uri is {uri}; only https addresses are downloaded. Fetch the archive yourself and pass it with --source."
        ));
    }
    let partial = dir.join("download");
    say(&format!("downloading {uri}"));
    let status = Command::new("curl")
        .args(["--fail", "--location", "--silent", "--show-error"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--max-filesize", "268435456", "--max-time", "900"])
        .arg("--output")
        .arg(&partial)
        .arg("--")
        .arg(uri)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("cannot run `curl`: {e}"))?;
    if !status.success() {
        return Err(format!("could not download {uri} ({status})"));
    }
    // The unpacker goes by the file's name; name it by what it starts with.
    let mut start = [0u8; 2];
    let gzipped = {
        use std::io::Read;
        let mut file = fs::File::open(&partial).map_err(|e| e.to_string())?;
        file.read_exact(&mut start).is_ok() && start == [0x1f, 0x8b]
    };
    let archive = dir.join(if gzipped {
        "source.tar.gz"
    } else {
        "source.tar"
    });
    fs::rename(&partial, &archive).map_err(|e| e.to_string())?;
    Ok(archive)
}

/// The address a statement is made by.
fn verifier_address(args: &VerifyArgs) -> Result<String, Failure> {
    if let Some(address) = &args.verifier {
        return Ok(address.clone());
    }
    let account = args
        .chain
        .source_account
        .as_ref()
        .ok_or("--attest needs --source-account: the identity that signs the statement")?;
    if account.len() == 56 && account.starts_with('G') {
        return Ok(account.clone());
    }
    Ok(stellar(&[
        "keys".to_string(),
        "public-key".to_string(),
        account.clone(),
    ])?
    .stdout)
}

/// Record the outcome in the registry and read it back.
fn attest(
    args: &VerifyArgs,
    registry: &str,
    wasm_hash: &str,
    recipe: &Recipe,
    built: Option<&str>,
) -> Result<serde_json::Value, Failure> {
    let chain = &args.chain;
    let verifier = verifier_address(args)?;
    let recipe_id = hex::encode(recipe.id());
    let mut transactions = serde_json::Map::new();

    let known = invoke(
        chain,
        registry,
        false,
        "recipe",
        &[("recipe_id", recipe_id.clone())],
    )?;
    if parsed(&known, "recipe")?.is_null() {
        say("the registry does not have this recipe yet; adding it");
        let proposed = invoke(
            chain,
            registry,
            true,
            "propose",
            &[("recipe", recipe.to_json().to_string())],
        )?;
        if parsed(&proposed, "propose")?.as_str() != Some(recipe_id.as_str()) {
            return Err(format!(
                "the registry gave this recipe another id than {recipe_id}: {}",
                proposed.stdout
            ));
        }
        transactions.insert("propose".to_string(), json!(proposed.transaction()));
    }

    let outcome = match built {
        None => json!("Reproduced"),
        Some(hash) => json!({ "Mismatch": hash }),
    };
    let statement_arguments = [
        ("verifier", verifier.clone()),
        ("wasm_hash", wasm_hash.to_string()),
        ("recipe_id", recipe_id.clone()),
        ("outcome", outcome.to_string()),
    ];
    let reading = [
        ("verifier", verifier.clone()),
        ("wasm_hash", wasm_hash.to_string()),
    ];

    // A submission can be dropped on the way; what counts is what the
    // registry says afterwards.
    let mut last_failure = String::new();
    for attempt in 1..=2 {
        match invoke(chain, registry, true, "attest", &statement_arguments) {
            Ok(sent) => {
                transactions.insert("attest".to_string(), json!(sent.transaction()));
            }
            Err(failure) => last_failure = failure,
        }
        let recorded = parsed(
            &invoke(chain, registry, false, "statement", &reading)?,
            "statement",
        )?;
        if recorded["recipe_id"].as_str() == Some(recipe_id.as_str())
            && recorded["outcome"] == outcome
        {
            return Ok(json!({
                "registry": registry,
                "verifier": verifier,
                "statement": recorded,
                "transactions": transactions,
            }));
        }
        if attempt == 1 {
            say("the registry does not show the statement yet; sending it once more");
        }
    }
    Err(format!(
        "the statement was sent but the registry does not show it. {last_failure}"
    ))
}

fn verify(args: VerifyArgs) -> Result<u8, Failure> {
    let wasm = load(&args.target, &args.chain)?;
    let wasm_hash = hex::encode(sha256(&wasm));
    let entries = meta::entries(&wasm).map_err(|e| e.to_string())?;

    let recipe = match (&args.recipe_id, &args.registry) {
        (Some(id), Some(registry)) => {
            let answer = invoke(&args.chain, registry, false, "recipe", &[("recipe_id", id.clone())])?;
            let value = parsed(&answer, "recipe")?;
            if value.is_null() {
                return Err(format!("the registry has no recipe {id}"));
            }
            let recipe = Recipe::from_json(&value).map_err(|e| e.to_string())?;
            if hex::encode(recipe.id()) != *id {
                return Err(format!("the recipe the network returned is not recipe {id}"));
            }
            recipe
        }
        _ => Recipe::from_meta(&entries).map_err(|e| e.to_string())?.ok_or(
            "this wasm records no build recipe. If someone proposed one in the registry, name it with --recipe-id and --registry.",
        )?,
    };
    let recipe_id = hex::encode(recipe.id());
    say(&format!("wasm    {wasm_hash}"));
    say(&format!("recipe  {recipe_id}"));

    let work = work_dir()?;
    let built = (|| {
        let archive = match (&args.source, recipe.source_uri()) {
            (Some(path), _) => path.clone(),
            (None, Some(uri)) => download(uri, work.path())?,
            (None, None) => {
                return Err(
                    "the recipe names no source_uri; pass the archive with --source".to_string(),
                )
            }
        };
        let unpacked = work.path().join("source");
        fs::create_dir(&unpacked).map_err(|e| e.to_string())?;
        run_build(
            &args.container,
            &recipe,
            &replay::replayed_meta(&entries),
            &archive,
            &unpacked,
        )
    })();
    clean_up(&args.container, recipe.bldimg(), work);
    let products = built?;

    let reproduced = products.iter().any(|p| hex::encode(p.hash) == wasm_hash);
    let got = if reproduced {
        None
    } else {
        let chosen = match (&args.artifact, products.as_slice()) {
            (Some(path), _) => products.iter().find(|p| &p.path == path),
            (None, [only]) => Some(only),
            (None, _) => None,
        };
        match chosen {
            Some(product) => Some(hex::encode(product.hash)),
            None => {
                print_json(
                    &json!({ "wasm_hash": wasm_hash, "recipe_id": recipe_id, "outcome": "unclear", "built": products_json(&products) }),
                );
                return Err(format!(
                    "the build wrote {} wasm files and none of them is the wasm being checked. Say which one to report with --artifact, or use a recipe that builds one contract.",
                    products.len()
                ));
            }
        }
    };

    let mut report = json!({
        "wasm_hash": wasm_hash,
        "recipe_id": recipe_id,
        "recipe": recipe.to_json(),
        "outcome": if reproduced { "reproduced" } else { "mismatch" },
        "built": products_json(&products),
    });
    match &got {
        None => say("REPRODUCED: the rebuild is byte-for-byte the wasm being checked"),
        Some(hash) => say(&format!("MISMATCH: the rebuild has hash {hash}")),
    }

    if args.attest {
        let registry = args
            .registry
            .as_deref()
            .ok_or("--attest needs --registry")?;
        let receipt = attest(&args, registry, &wasm_hash, &recipe, got.as_deref());
        match receipt {
            Ok(receipt) => {
                say(&format!(
                    "recorded in the registry at ledger {}",
                    receipt["statement"]["ledger"]
                ));
                report["attested"] = receipt;
            }
            Err(failure) => {
                print_json(&report);
                return Err(failure);
            }
        }
    }
    print_json(&report);
    Ok(if reproduced { DONE } else { NO })
}

fn status(args: StatusArgs) -> Result<u8, Failure> {
    // Reading needs some funded account to simulate as; a verifier will do.
    let chain = args.chain.reading_as(&args.verifiers[0]);
    let verifiers = json!(args.verifiers).to_string();
    let (wasm_hash, tally) = match (&args.contract, &args.wasm_hash) {
        (Some(contract), _) => {
            let answer = invoke(
                &chain,
                &args.registry,
                false,
                "tally_contract",
                &[("contract", contract.clone()), ("verifiers", verifiers)],
            )?;
            let value = parsed(&answer, "tally_contract")?;
            (
                value["wasm_hash"].as_str().unwrap_or_default().to_string(),
                value["tally"].clone(),
            )
        }
        (None, Some(hash)) => {
            let answer = invoke(
                &chain,
                &args.registry,
                false,
                "tally",
                &[("wasm_hash", hash.clone()), ("verifiers", verifiers)],
            )?;
            (hash.clone(), parsed(&answer, "tally")?)
        }
        (None, None) => return Err("name a --contract or a --wasm-hash".to_string()),
    };

    let confirmations = tally["confirmations"].as_u64().unwrap_or(0);
    let objections = tally["objections"].as_u64().unwrap_or(0);
    let verified = confirmations >= u64::from(args.threshold) && objections == 0;
    print_json(&json!({
        "contract": args.contract,
        "wasm_hash": wasm_hash,
        "verified": verified,
        "threshold": args.threshold,
        "tally": tally,
    }));
    let named = args.verifiers.len();
    if verified {
        say(&format!(
            "VERIFIED: {confirmations} of the {named} verifiers you named reproduced wasm {wasm_hash} from recipe {}; none objects",
            tally["recipe_id"].as_str().unwrap_or("?")
        ));
        Ok(DONE)
    } else if objections > 0 {
        say(&format!(
            "NOT VERIFIED: {objections} of the {named} verifiers you named built something else from the recipe ({confirmations} reproduced it)"
        ));
        Ok(NO)
    } else {
        say(&format!(
            "NOT VERIFIED: {confirmations} of the {named} verifiers you named reproduced wasm {wasm_hash}; you asked for {}",
            args.threshold
        ));
        Ok(NO)
    }
}
