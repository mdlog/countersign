//! Everything on the network, by way of the `stellar` command. No key passes
//! through here: the Stellar CLI finds it, signs and sends.

use crate::{sha256, work_dir, Failure};
use clap::Args;
use countersign::events::{self, is_hash, Request};
use countersign::policy;
use std::fs;
use std::process::{Command, Stdio};

/// Where the Stellar CLI should look, and who it should act as.
#[derive(Args, Clone)]
pub struct Chain {
    /// Network, by the name the Stellar CLI knows it (for example `testnet`).
    #[arg(long)]
    pub network: Option<String>,
    /// RPC server, instead of a named network.
    #[arg(long)]
    pub rpc_url: Option<String>,
    /// Network passphrase, with --rpc-url.
    #[arg(long)]
    pub network_passphrase: Option<String>,
    /// Identity (or, for reading, any funded address) the Stellar CLI acts as.
    #[arg(long)]
    pub source_account: Option<String>,
}

impl Chain {
    pub fn flags(&self, with_account: bool) -> Vec<String> {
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

    /// The same network, read as the first of `accounts` that can be the
    /// source of a transaction, unless the caller already named one.
    pub fn reading_as(&self, accounts: &[String]) -> Chain {
        let mut chain = self.clone();
        if chain.source_account.is_none() {
            chain.source_account = accounts
                .iter()
                .find(|account| account.starts_with('G'))
                .cloned();
        }
        chain
    }

    /// The address of the account that signs.
    pub fn account_address(&self) -> Result<String, Failure> {
        let account = self
            .source_account
            .as_ref()
            .ok_or("this needs --source-account: the identity that signs")?;
        if account.starts_with('G') && events::is_address(account) {
            return Ok(account.clone());
        }
        Ok(stellar(&words(&["keys", "public-key", account]))?.stdout)
    }

    fn run(&self, command: &[&str]) -> Result<Ran, Failure> {
        let mut arguments = words(command);
        arguments.extend(self.flags(false));
        stellar(&arguments)
    }

    fn fetch(&self, which: &[&str]) -> Result<Vec<u8>, Failure> {
        let dir = work_dir()?;
        let file = dir.path().join("fetched.wasm");
        let path = file.display().to_string();
        let mut command = vec!["contract", "fetch", "--out-file", &path];
        command.extend(which);
        self.run(&command)?;
        fs::read(&file).map_err(|e| format!("{path}: {e}"))
    }

    /// A wasm installed on the network, by its hash.
    pub fn wasm(&self, hash: &str) -> Result<Vec<u8>, Failure> {
        if !is_hash(hash) {
            return Err(format!(
                "{hash:?} is not a wasm hash (64 lowercase hex digits)"
            ));
        }
        let bytes = self.fetch(&["--wasm-hash", hash])?;
        if hex::encode(sha256(&bytes)) != hash {
            return Err(format!(
                "the network returned a wasm whose hash is not {hash}"
            ));
        }
        Ok(bytes)
    }

    /// The wasm a contract runs right now.
    pub fn wasm_of(&self, contract: &str) -> Result<Vec<u8>, Failure> {
        self.fetch(&["--id", contract])
    }

    fn instance(&self, id: &str) -> Result<String, Failure> {
        let ran = self.run(&[
            "ledger",
            "entry",
            "fetch",
            "contract-data",
            "--contract",
            id,
            "--instance",
        ])?;
        Ok(ran.stdout)
    }

    /// What the ledger says about a contract: its code, and its guard policy.
    pub fn contract(&self, id: &str) -> Result<policy::Contract, Failure> {
        policy::read(&self.instance(id)?).map_err(|failure| format!("{id}: {failure}"))
    }

    /// The hash of the wasm a contract was given, if it has one of its own.
    pub fn wasm_hash_of(&self, id: &str) -> Result<Option<String>, Failure> {
        policy::wasm_hash(&self.instance(id)?).map_err(|failure| format!("{id}: {failure}"))
    }

    /// The oldest ledger the RPC server still has events of, and the latest.
    pub fn ledgers(&self) -> Result<(u32, u32), Failure> {
        let ran = self.run(&["network", "health", "--output", "json"])?;
        let health = parsed(&ran, "network health")?;
        let ledger = |name: &str| {
            health[name]
                .as_u64()
                .and_then(|sequence| u32::try_from(sequence).ok())
                .ok_or_else(|| format!("the RPC server does not say what its {name} is"))
        };
        Ok((ledger("oldestLedger")?, ledger("latestLedger")?))
    }

    /// The requests published through a registry from ledger `first` to
    /// ledger `last`: by `author`, or by anyone.
    pub fn requests(
        &self,
        registry: &str,
        author: Option<&str>,
        first: u32,
        last: u32,
    ) -> Result<Vec<Request>, Failure> {
        let topics = events::request_topics(author)?;
        let size = PAGE.to_string();
        let mut found = Vec::new();
        for start in events::windows(first, last) {
            let mut from = ("--start-ledger", start.to_string());
            loop {
                let ran = self.run(&[
                    "events", "--id", registry, "--topic", &topics, from.0, &from.1, "--count",
                    &size, "--output", "json",
                ])?;
                for request in events::requests(&ran.stdout) {
                    if !found.contains(&request) {
                        found.push(request);
                    }
                }
                match events::next_page(&ran.stdout, PAGE) {
                    Some(cursor) => from = ("--cursor", cursor),
                    None => break,
                }
            }
        }
        Ok(found)
    }
}

/// Events to ask for at a time.
const PAGE: usize = 1000;

pub fn words(command: &[&str]) -> Vec<String> {
    command.iter().map(|word| word.to_string()).collect()
}

/// What a run of the `stellar` command gave back.
pub struct Ran {
    pub stdout: String,
    pub stderr: String,
}

impl Ran {
    /// The hash of the transaction the command sent, if it printed one.
    pub fn transaction(&self) -> Option<String> {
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

pub fn stellar(arguments: &[String]) -> Result<Ran, Failure> {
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
pub fn invoke(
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
    // Left to itself, the Stellar CLI signs and sends whenever a call would
    // change something. Which contract is read here can be a stranger's
    // choice, so a read must never turn into that.
    all.push(if send { "--send=yes" } else { "--send=no" }.to_string());
    all.push("--".to_string());
    all.push(function.to_string());
    for (name, value) in arguments {
        all.push(format!("--{name}"));
        all.push(value.clone());
    }
    stellar(&all).map_err(|failure| format!("calling `{function}` on {contract}: {failure}"))
}

pub fn parsed(ran: &Ran, what: &str) -> Result<serde_json::Value, Failure> {
    serde_json::from_str(&ran.stdout).map_err(|e| {
        format!(
            "the Stellar CLI's answer to `{what}` is not JSON ({e}): {}",
            ran.stdout
        )
    })
}
