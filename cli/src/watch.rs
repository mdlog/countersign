//! Being a verifier: look at the ledger every so often, rebuild what has not
//! been checked yet, and record the results.
//!
//! There is no state to keep or lose. What has been checked is what the
//! registry has a statement about, so a watcher can be stopped, moved or run
//! from a scheduled job.

use crate::chain::Chain;
use crate::registry::Registry;
use crate::sandbox::Container;
use crate::verify::{check, recorded_recipe, Source};
use crate::{say, Failure, DONE, FAILED};
use clap::Args;
use countersign::events::{is_address, Request};
use countersign::watching::{is_fair, is_work, wait_after};
use serde_json::json;
use std::time::{Duration, Instant};

#[derive(Args)]
pub struct WatchArgs {
    /// The Countersign registry contract.
    #[arg(long, value_name = "CONTRACT_ID")]
    registry: String,
    /// A contract to keep checked: whatever wasm it runs (repeatable).
    #[arg(long = "contract", value_name = "CONTRACT_ID")]
    contracts: Vec<String>,
    /// An account whose requests to act on (repeatable).
    #[arg(long = "author", value_name = "ADDRESS")]
    authors: Vec<String>,
    /// Act on anybody's requests. Anyone can then have this machine build
    /// what they like, as often as they like.
    #[arg(long, conflicts_with = "authors")]
    any_author: bool,
    /// How far back to look for requests at the start, in ledgers. A day is
    /// about 17,280; servers keep about a week.
    #[arg(long, value_name = "LEDGERS", default_value_t = 17_280)]
    look_back: u32,
    /// Seconds between two looks at the ledger.
    #[arg(long, value_name = "SECONDS", default_value_t = 60)]
    every: u64,
    /// Look once, do what there is to do, and stop.
    #[arg(long)]
    once: bool,
    #[command(flatten)]
    source: Source,
    #[command(flatten)]
    chain: Chain,
    #[command(flatten)]
    container: Container,
}

/// A wasm to check. Without a recipe, the one the wasm records.
#[derive(Debug, Eq, PartialEq)]
struct Task {
    wasm_hash: String,
    recipe_id: Option<String>,
}

/// A task that is not done, and when to try it next.
struct Waiting {
    task: Task,
    failures: u32,
    again: Instant,
}

pub fn watch(args: WatchArgs) -> Result<u8, Failure> {
    if args.contracts.is_empty() && args.authors.is_empty() && !args.any_author {
        return Err("nothing to watch: name a --contract, an --author, or use --any-author".into());
    }
    if let Some(odd) = args.authors.iter().find(|author| !is_address(author)) {
        return Err(format!("{odd:?} is not an address"));
    }
    let verifier = args.chain.account_address()?;
    say(&format!("verifying as {verifier}"));

    // What is not done yet; and what was done since the start, because not
    // everything that is done leaves a statement to go by.
    let mut waiting: Vec<Waiting> = Vec::new();
    let mut done: Vec<Task> = Vec::new();
    let mut from = None;
    loop {
        let (tasks, looked) = tasks(&args, &mut from);
        for task in tasks {
            if !done.contains(&task) && !waiting.iter().any(|known| known.task == task) {
                waiting.push(Waiting {
                    task,
                    failures: 0,
                    again: Instant::now(),
                });
            }
        }
        let mut unfinished = Vec::new();
        for mut next in std::mem::take(&mut waiting) {
            if next.again > Instant::now() {
                unfinished.push(next);
                continue;
            }
            let Err(failure) = work_on(&args, &verifier, &next.task) else {
                done.push(next.task);
                continue;
            };
            let wasm_hash = &next.task.wasm_hash;
            say(&format!("error: {wasm_hash}: {failure}"));
            println!(
                "{}",
                json!({ "wasm_hash": wasm_hash, "outcome": "not checked", "why": failure })
            );
            next.failures += 1;
            next.again =
                Instant::now() + Duration::from_secs(wait_after(next.failures, args.every));
            unfinished.push(next);
        }
        waiting = unfinished;
        if args.once {
            return Ok(if looked && waiting.is_empty() {
                DONE
            } else {
                FAILED
            });
        }
        std::thread::sleep(Duration::from_secs(args.every));
    }
}

/// What the ledger has for this verifier to look at, and whether everything
/// could be read. What could not is reported and left for the next time; it
/// does not hold up the rest.
///
/// Requests are read from `from` on, and `from` moves up only once they have
/// all been read.
fn tasks(args: &WatchArgs, from: &mut Option<u32>) -> (Vec<Task>, bool) {
    let mut tasks = Vec::new();
    let mut looked = true;
    let mut failed = |failure: Failure| {
        say(&format!("error: {failure}"));
        looked = false;
    };
    for contract in &args.contracts {
        match args.chain.wasm_hash_of(contract) {
            Ok(Some(wasm_hash)) => tasks.push(Task {
                wasm_hash,
                recipe_id: None,
            }),
            Ok(None) => say(&format!(
                "note: {contract} does not run a wasm of its own; skipped"
            )),
            Err(failure) => failed(failure),
        }
    }
    if args.any_author || !args.authors.is_empty() {
        match requests(args, from) {
            Ok(requests) => tasks.extend(requests.into_iter().map(|request| Task {
                wasm_hash: request.wasm_hash,
                recipe_id: Some(request.recipe_id),
            })),
            Err(failure) => failed(failure),
        }
    }
    (tasks, looked)
}

fn requests(args: &WatchArgs, from: &mut Option<u32>) -> Result<Vec<Request>, Failure> {
    let (oldest, latest) = args.chain.ledgers()?;
    // A server with a long history forgets the start of it while it is being
    // asked. One with a short history has not begun to forget.
    let oldest = oldest.saturating_add((latest.saturating_sub(oldest) / 100).min(100));
    let wanted = from.unwrap_or_else(|| latest.saturating_sub(args.look_back));
    if from.is_none() && wanted < oldest {
        say(&format!(
            "note: the RPC server only has requests since ledger {oldest}"
        ));
    }
    let first = wanted.max(oldest);
    let mut found = Vec::new();
    if args.any_author {
        found = args.chain.requests(&args.registry, None, first, latest)?;
    }
    for author in &args.authors {
        found.extend(
            args.chain
                .requests(&args.registry, Some(author), first, latest)?,
        );
    }
    // Look at the newest ledgers again next time: a server can be behind
    // another one, and what is already done is not done twice.
    *from = Some(latest.saturating_sub(100));
    Ok(found)
}

/// Check one wasm and record the result, unless this verifier already has a
/// statement about it that answers the question.
fn work_on(args: &WatchArgs, verifier: &str, task: &Task) -> Result<(), Failure> {
    let registry = Registry::new(&args.chain, &args.registry);
    let said = registry.statement(verifier, &task.wasm_hash)?;
    if !is_work(&said, task.recipe_id.as_deref()) {
        return Ok(());
    }

    let wasm = args.chain.wasm(&task.wasm_hash)?;
    let claimed = recorded_recipe(&wasm);
    let claims = claimed.as_ref().ok().map(|recipe| hex::encode(recipe.id()));
    let recipe = match &task.recipe_id {
        None => claimed?,
        Some(recipe_id) => registry.recipe(recipe_id)?,
    };
    let checked = check(&wasm, &recipe, &args.source, None, &args.container)?;
    let mut report = checked.to_json();
    if is_fair(
        checked.reproduced(),
        &checked.recipe_id(),
        claims.as_deref(),
    ) {
        report["attested"] = registry.attest(verifier, &checked)?;
    } else {
        say("not recorded: the code does not claim to come from the recipe it was asked about");
    }
    println!("{report}");
    Ok(())
}
