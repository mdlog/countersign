//! Reading a guarded contract's policy from the ledger, as the Stellar CLI
//! prints it. The names and shapes are those of the `countersign-guard`
//! library.

use serde_json::Value;
use std::collections::BTreeSet;

/// The most verifiers a policy may name.
pub const MAX_VERIFIERS: usize = 16;

/// Who a contract trusts to rebuild code, and how many of them must agree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Policy {
    /// Seconds between announcing another policy and it taking effect.
    /// `None`: this one cannot be replaced.
    pub notice: Option<u64>,
    pub registry: String,
    pub threshold: u32,
    pub verifiers: Vec<String>,
}

/// What the ledger says about a contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Contract {
    /// The wasm it was given. `None` for one that runs whatever a reference
    /// points at, or that is built into the network.
    pub wasm_hash: Option<String>,
    /// The guard's policy, if the contract stores one.
    pub policy: Option<Policy>,
    /// An announced policy, and the ledger time it can take effect.
    pub pending: Option<(u64, Policy)>,
}

/// The value stored under a symbol, in a map or a contract's storage.
fn field<'a>(entries: &'a Value, name: &str) -> Option<&'a Value> {
    entries
        .as_array()?
        .iter()
        .find(|entry| entry["key"]["symbol"] == name)
        .map(|entry| &entry["val"])
}

/// A 64-bit number, which JSON writers print bare or in quotes.
fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

impl Policy {
    /// `None` for anything the guard would refuse to store. A contract that
    /// does not use the guard can put what it likes under the guard's name,
    /// and "0 of 3 verifiers" must not pass for a quorum.
    fn from_value(value: &Value) -> Option<Policy> {
        let map = &value["map"];
        let policy = Policy {
            notice: match field(map, "notice") {
                None => None,
                Some(value) if value == "void" => None,
                Some(value) => Some(number(&value["u64"])?),
            },
            registry: field(map, "registry")?["address"].as_str()?.to_string(),
            threshold: u32::try_from(field(map, "threshold")?["u32"].as_u64()?).ok()?,
            verifiers: field(map, "verifiers")?["vec"]
                .as_array()?
                .iter()
                .map(|verifier| Some(verifier["address"].as_str()?.to_string()))
                .collect::<Option<_>>()?,
        };
        let named = policy.verifiers.len();
        let distinct: BTreeSet<&String> = policy.verifiers.iter().collect();
        let sound = named <= MAX_VERIFIERS
            && distinct.len() == named
            && (1..=named).contains(&(policy.threshold as usize));
        sound.then_some(policy)
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "notice": self.notice,
            "registry": self.registry,
            "threshold": self.threshold,
            "verifiers": self.verifiers,
        })
    }
}

impl Policy {
    /// What `next` would change for the people who rely on this policy, in
    /// words. The registry comes first: whoever picks the registry picks the
    /// answers, whatever verifiers are named.
    pub fn changes(&self, next: &Policy) -> Vec<String> {
        let mut changes = Vec::new();
        if next.registry != self.registry {
            changes.push(format!(
                "it would ask ANOTHER REGISTRY, {}, whose answers can be anything its author likes",
                next.registry
            ));
        }
        if (next.threshold, &next.verifiers) != (self.threshold, &self.verifiers) {
            changes.push(format!(
                "it would take {} of: {}",
                next.threshold,
                next.verifiers.join(", ")
            ));
        }
        if next.notice != self.notice {
            changes.push(match next.notice {
                Some(seconds) => {
                    format!("the notice before the next change would be {seconds} seconds")
                }
                None => "it could never be changed again".to_string(),
            });
        }
        if changes.is_empty() {
            changes.push("nothing: it is the same policy".to_string());
        }
        changes
    }
}

fn instance(printed: &str) -> Result<Value, String> {
    let mut answer: Value =
        serde_json::from_str(printed).map_err(|e| format!("the ledger entry is not JSON: {e}"))?;
    answer
        .pointer_mut("/entries/0/val/contract_data/val/contract_instance")
        .map(Value::take)
        .ok_or_else(|| "there is no such contract on this network".to_string())
}

/// The wasm a contract was given. `None` for one that runs whatever a
/// reference points at, or that is built into the network.
pub fn wasm_hash(printed: &str) -> Result<Option<String>, String> {
    Ok(instance(printed)?["executable"]["wasm"]
        .as_str()
        .map(str::to_string))
}

/// Read what `stellar ledger entry fetch contract-data --instance` prints.
pub fn read(printed: &str) -> Result<Contract, String> {
    let instance = instance(printed)?;
    let storage = &instance["storage"];
    let unreadable =
        "it stores a policy that the guard would never accept, so nothing it says can be relied on";
    let policy = field(storage, "cs_policy")
        .map(|value| Policy::from_value(value).ok_or(unreadable))
        .transpose()?;
    let pending = field(storage, "cs_next")
        .map(|value| {
            let effective_at = number(&field(&value["map"], "effective_at")?["u64"])?;
            let policy = Policy::from_value(field(&value["map"], "policy")?)?;
            Some((effective_at, policy))
        })
        .map(|pending| pending.ok_or(unreadable))
        .transpose()?;
    Ok(Contract {
        wasm_hash: instance["executable"]["wasm"].as_str().map(str::to_string),
        policy,
        pending,
    })
}
