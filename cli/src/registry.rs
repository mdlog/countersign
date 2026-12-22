//! The Countersign registry, called through the Stellar CLI.

use crate::chain::{invoke, parsed, Chain, Ran};
use crate::verify::Checked;
use crate::{say, Failure};
use countersign::recipe::Recipe;
use serde_json::{json, Map, Value};

pub struct Registry<'a> {
    chain: &'a Chain,
    id: &'a str,
}

impl<'a> Registry<'a> {
    pub fn new(chain: &'a Chain, id: &'a str) -> Self {
        Registry { chain, id }
    }

    fn call(
        &self,
        send: bool,
        function: &str,
        arguments: &[(&str, String)],
    ) -> Result<(Value, Ran), Failure> {
        let ran = invoke(self.chain, self.id, send, function, arguments)?;
        Ok((parsed(&ran, function)?, ran))
    }

    fn read(&self, function: &str, arguments: &[(&str, String)]) -> Result<Value, Failure> {
        Ok(self.call(false, function, arguments)?.0)
    }

    /// A stored recipe. Its id is worked out again here, not believed.
    pub fn recipe(&self, id: &str) -> Result<Recipe, Failure> {
        let value = self.read("recipe", &[("recipe_id", id.to_string())])?;
        if value.is_null() {
            return Err(format!("the registry has no recipe {id}"));
        }
        let recipe = Recipe::from_json(&value).map_err(|e| e.to_string())?;
        if hex::encode(recipe.id()) != id {
            return Err(format!(
                "the recipe the network returned is not recipe {id}"
            ));
        }
        Ok(recipe)
    }

    /// Store a recipe unless the registry already has it. Returns the
    /// transaction, if one was needed.
    fn ensure(&self, recipe: &Recipe) -> Result<Option<String>, Failure> {
        let id = hex::encode(recipe.id());
        if !self.read("recipe", &[("recipe_id", id.clone())])?.is_null() {
            return Ok(None);
        }
        say("the registry does not have this recipe yet; adding it");
        let (answer, ran) =
            self.call(true, "propose", &[("recipe", recipe.to_json().to_string())])?;
        if answer.as_str() != Some(id.as_str()) {
            return Err(format!(
                "the registry gave this recipe another id than {id}: {}",
                ran.stdout
            ));
        }
        Ok(ran.transaction())
    }

    /// A verifier's current statement about a wasm, or null.
    pub fn statement(&self, verifier: &str, wasm_hash: &str) -> Result<Value, Failure> {
        self.read(
            "statement",
            &[
                ("verifier", verifier.to_string()),
                ("wasm_hash", wasm_hash.to_string()),
            ],
        )
    }

    /// Record what a check found, and read it back.
    pub fn attest(&self, verifier: &str, checked: &Checked) -> Result<Value, Failure> {
        let recipe_id = checked.recipe_id();
        let mut transactions = Map::new();
        if let Some(hash) = self.ensure(&checked.recipe)? {
            transactions.insert("propose".to_string(), json!(hash));
        }

        let outcome = match &checked.got {
            None => json!("Reproduced"),
            Some(hash) => json!({ "Mismatch": hash }),
        };
        let arguments = [
            ("verifier", verifier.to_string()),
            ("wasm_hash", checked.wasm_hash.clone()),
            ("recipe_id", recipe_id.clone()),
            ("outcome", outcome.to_string()),
        ];

        // A submission can be dropped on the way; what counts is what the
        // registry says afterwards.
        let mut last_failure = String::new();
        for attempt in 1..=2 {
            match invoke(self.chain, self.id, true, "attest", &arguments) {
                Ok(sent) => {
                    transactions.insert("attest".to_string(), json!(sent.transaction()));
                }
                Err(failure) => last_failure = failure,
            }
            let recorded = self.statement(verifier, &checked.wasm_hash)?;
            if recorded["recipe_id"].as_str() == Some(recipe_id.as_str())
                && recorded["outcome"] == outcome
            {
                say(&format!(
                    "recorded in the registry at ledger {}",
                    recorded["ledger"]
                ));
                return Ok(json!({
                    "registry": self.id,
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

    /// Ask verifiers to rebuild a wasm from a recipe. Returns the
    /// transactions it took.
    pub fn request(
        &self,
        author: &str,
        wasm_hash: &str,
        recipe: &Recipe,
    ) -> Result<Value, Failure> {
        let mut transactions = Map::new();
        if let Some(hash) = self.ensure(recipe)? {
            transactions.insert("propose".to_string(), json!(hash));
        }
        let sent = invoke(
            self.chain,
            self.id,
            true,
            "request",
            &[
                ("author", author.to_string()),
                ("wasm_hash", wasm_hash.to_string()),
                ("recipe_id", hex::encode(recipe.id())),
            ],
        )?;
        transactions.insert("request".to_string(), json!(sent.transaction()));
        Ok(Value::Object(transactions))
    }

    pub fn tally(&self, wasm_hash: &str, verifiers: &[String]) -> Result<Value, Failure> {
        self.read(
            "tally",
            &[
                ("wasm_hash", wasm_hash.to_string()),
                ("verifiers", json!(verifiers).to_string()),
            ],
        )
    }

    /// The wasm a contract runs right now, and the tally for it.
    pub fn tally_contract(
        &self,
        contract: &str,
        verifiers: &[String],
    ) -> Result<(String, Value), Failure> {
        let answer = self.read(
            "tally_contract",
            &[
                ("contract", contract.to_string()),
                ("verifiers", json!(verifiers).to_string()),
            ],
        )?;
        let wasm_hash = answer["wasm_hash"]
            .as_str()
            .ok_or("the registry's answer names no wasm")?;
        Ok((wasm_hash.to_string(), answer["tally"].clone()))
    }
}
