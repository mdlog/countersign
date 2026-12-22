//! Everything on the network, by way of the `stellar` command. No key passes
//! through here: the Stellar CLI finds it, signs and sends.

use crate::{is_hash, Failure};
use clap::Args;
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

    /// The same network, read as `account`.
    pub fn reading_as(&self, account: &str) -> Chain {
        let mut chain = self.clone();
        if chain.source_account.is_none() {
            chain.source_account = Some(account.to_string());
        }
        chain
    }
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

pub fn parsed(ran: &Ran, what: &str) -> Result<serde_json::Value, Failure> {
    serde_json::from_str(&ran.stdout).map_err(|e| {
        format!(
            "the Stellar CLI's answer to `{what}` is not JSON ({e}): {}",
            ran.stdout
        )
    })
}
