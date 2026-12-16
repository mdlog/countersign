//! A build recipe: the SEP-58 fields, in the canonical form the registry
//! stores.

use sha2::{Digest, Sha256};
use std::fmt;
use stellar_xdr::{Limits, ScBytes, ScMap, ScMapEntry, ScString, ScSymbol, ScVal, ScVec, WriteXdr};

/// Most `bldarg` entries the registry stores.
pub const MAX_BLDARG: usize = 16;
/// Most `bldopt` entries the registry stores.
pub const MAX_BLDOPT: usize = 32;
/// Longest `bldimg`, `bldarg` or `bldopt` the registry stores, in bytes.
pub const MAX_VALUE_LEN: usize = 256;
/// Longest `source_uri` the registry stores, in bytes.
pub const MAX_URI_LEN: usize = 512;

/// What SEP-58 says is run when no `bldarg` is recorded.
const DEFAULT_COMMAND: [&str; 2] = ["contract", "build"];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recipe {
    bldarg: Vec<String>,
    bldimg: String,
    bldopt: Vec<String>,
    source_sha256: [u8; 32],
    source_uri: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RecipeError {
    /// A field the recipe cannot do without is absent.
    Missing(&'static str),
    /// A field that can only appear once appears more than once.
    Repeated(&'static str),
    /// A value does not match the format SEP-58 gives for its field.
    Malformed { field: &'static str, value: String },
    /// A value is longer than the registry stores.
    TooLong { field: &'static str, value: String },
    /// A field has more entries than the registry stores.
    TooMany(&'static str),
}

impl fmt::Display for RecipeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecipeError::Missing(field) => write!(f, "the recipe has no {field}"),
            RecipeError::Repeated(field) => write!(f, "{field} is recorded more than once"),
            RecipeError::Malformed { field, value } => {
                write!(f, "{value:?} is not a valid {field} (SEP-58)")
            }
            RecipeError::TooLong { field, value } => {
                write!(
                    f,
                    "this {field} is longer than the registry stores: {value:?}"
                )
            }
            RecipeError::TooMany(field) => {
                write!(f, "there are more {field} entries than the registry stores")
            }
        }
    }
}

fn checked(
    field: &'static str,
    value: &str,
    matches: fn(&[u8]) -> bool,
    max: usize,
) -> Result<String, RecipeError> {
    if !matches(value.as_bytes()) {
        return Err(RecipeError::Malformed {
            field,
            value: value.to_string(),
        });
    }
    if value.len() > max {
        return Err(RecipeError::TooLong {
            field,
            value: value.to_string(),
        });
    }
    Ok(value.to_string())
}

impl Recipe {
    /// Check the fields against SEP-58 and the registry's limits, and put
    /// them in the one form the registry accepts: options sorted and without
    /// repeats, the default command left out.
    pub fn new(
        bldimg: &str,
        bldarg: &[String],
        bldopt: &[String],
        source_sha256: &str,
        source_uri: Option<&str>,
    ) -> Result<Recipe, RecipeError> {
        let bldimg = checked("bldimg", bldimg, sep58::is_bldimg, MAX_VALUE_LEN)?;

        let mut arguments = Vec::new();
        for value in bldarg {
            arguments.push(checked("bldarg", value, sep58::is_bldarg, MAX_VALUE_LEN)?);
        }
        if arguments == DEFAULT_COMMAND {
            arguments.clear();
        }
        if arguments.len() > MAX_BLDARG {
            return Err(RecipeError::TooMany("bldarg"));
        }

        let mut options = Vec::new();
        for value in bldopt {
            options.push(checked("bldopt", value, sep58::is_bldopt, MAX_VALUE_LEN)?);
        }
        options.sort();
        options.dedup();
        if options.len() > MAX_BLDOPT {
            return Err(RecipeError::TooMany("bldopt"));
        }

        if !sep58::is_source_sha256(source_sha256.as_bytes()) {
            return Err(RecipeError::Malformed {
                field: "source_sha256",
                value: source_sha256.to_string(),
            });
        }
        let mut hash = [0u8; 32];
        hex::decode_to_slice(source_sha256, &mut hash).map_err(|_| RecipeError::Malformed {
            field: "source_sha256",
            value: source_sha256.to_string(),
        })?;

        let source_uri = match source_uri {
            Some(uri) => Some(checked(
                "source_uri",
                uri,
                sep58::is_source_uri,
                MAX_URI_LEN,
            )?),
            None => None,
        };

        Ok(Recipe {
            bldarg: arguments,
            bldimg,
            bldopt: options,
            source_sha256: hash,
            source_uri,
        })
    }

    /// The recipe a wasm records about itself, from its metadata entries.
    /// `None` when it records none of the SEP-58 fields.
    pub fn from_meta(entries: &[(String, String)]) -> Result<Option<Recipe>, RecipeError> {
        fn once<'a>(
            entries: &'a [(String, String)],
            field: &'static str,
        ) -> Result<Option<&'a str>, RecipeError> {
            let mut found = entries.iter().filter(|(key, _)| key == field);
            let first = found.next().map(|(_, value)| value.as_str());
            if found.next().is_some() {
                return Err(RecipeError::Repeated(field));
            }
            Ok(first)
        }
        fn all(entries: &[(String, String)], field: &str) -> Vec<String> {
            entries
                .iter()
                .filter(|(key, _)| key == field)
                .map(|(_, v)| v.clone())
                .collect()
        }

        let fields = ["bldimg", "bldarg", "bldopt", "source_sha256", "source_uri"];
        if !entries
            .iter()
            .any(|(key, _)| fields.contains(&key.as_str()))
        {
            return Ok(None);
        }
        let bldimg = once(entries, "bldimg")?.ok_or(RecipeError::Missing("bldimg"))?;
        let source_sha256 =
            once(entries, "source_sha256")?.ok_or(RecipeError::Missing("source_sha256"))?;
        let source_uri = once(entries, "source_uri")?;
        Recipe::new(
            bldimg,
            &all(entries, "bldarg"),
            &all(entries, "bldopt"),
            source_sha256,
            source_uri,
        )
        .map(Some)
    }

    /// Read the JSON form the Stellar CLI prints for the registry's `Recipe`.
    pub fn from_json(value: &serde_json::Value) -> Result<Recipe, RecipeError> {
        fn text<'a>(
            value: &'a serde_json::Value,
            field: &'static str,
        ) -> Result<&'a str, RecipeError> {
            value
                .get(field)
                .and_then(|v| v.as_str())
                .ok_or(RecipeError::Missing(field))
        }
        fn list(
            value: &serde_json::Value,
            field: &'static str,
        ) -> Result<Vec<String>, RecipeError> {
            let items = value
                .get(field)
                .and_then(|v| v.as_array())
                .ok_or(RecipeError::Missing(field))?;
            items
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(str::to_string)
                        .ok_or(RecipeError::Missing(field))
                })
                .collect()
        }

        let source_uri = match value.get("source_uri") {
            None | Some(serde_json::Value::Null) => None,
            Some(uri) => Some(uri.as_str().ok_or(RecipeError::Missing("source_uri"))?),
        };
        Recipe::new(
            text(value, "bldimg")?,
            &list(value, "bldarg")?,
            &list(value, "bldopt")?,
            text(value, "source_sha256")?,
            source_uri,
        )
    }

    /// The JSON form the Stellar CLI takes for the registry's `Recipe`.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "bldarg": self.bldarg,
            "bldimg": self.bldimg,
            "bldopt": self.bldopt,
            "source_sha256": hex::encode(self.source_sha256),
            "source_uri": self.source_uri,
        })
    }

    /// The registry's id for this recipe: the SHA-256 of the recipe as the
    /// contract encodes it (a map from field name to value, in XDR).
    pub fn id(&self) -> [u8; 32] {
        let encoded = self
            .to_scval()
            .to_xdr(Limits::none())
            .expect("a checked recipe encodes");
        Sha256::digest(encoded).into()
    }

    fn to_scval(&self) -> ScVal {
        fn string(value: &str) -> ScVal {
            ScVal::String(ScString(value.try_into().expect("length was checked")))
        }
        fn strings(values: &[String]) -> ScVal {
            let items: Vec<ScVal> = values.iter().map(|v| string(v)).collect();
            ScVal::Vec(Some(ScVec(items.try_into().expect("count was checked"))))
        }
        fn entry(key: &str, val: ScVal) -> ScMapEntry {
            ScMapEntry {
                key: ScVal::Symbol(ScSymbol(key.try_into().expect("a short name"))),
                val,
            }
        }

        // Field names in ascending order, as the contract's own encoding has them.
        let entries = vec![
            entry("bldarg", strings(&self.bldarg)),
            entry("bldimg", string(&self.bldimg)),
            entry("bldopt", strings(&self.bldopt)),
            entry(
                "source_sha256",
                ScVal::Bytes(ScBytes(
                    self.source_sha256.to_vec().try_into().expect("32 bytes"),
                )),
            ),
            entry(
                "source_uri",
                self.source_uri.as_deref().map_or(ScVal::Void, string),
            ),
        ];
        ScVal::Map(Some(ScMap(entries.try_into().expect("five entries"))))
    }

    /// What is passed to the image's entry point: the build arguments, or
    /// `contract build` when there are none, then the options.
    pub fn command(&self) -> Vec<String> {
        let mut command: Vec<String> = if self.bldarg.is_empty() {
            DEFAULT_COMMAND
                .iter()
                .map(|part| part.to_string())
                .collect()
        } else {
            self.bldarg.clone()
        };
        command.extend(self.bldopt.iter().cloned());
        command
    }

    /// Whether the recipe runs `stellar contract build`, the only command
    /// this tool replays.
    pub fn uses_default_command(&self) -> bool {
        self.bldarg.is_empty()
    }

    pub fn bldimg(&self) -> &str {
        &self.bldimg
    }

    pub fn bldarg(&self) -> &[String] {
        &self.bldarg
    }

    pub fn bldopt(&self) -> &[String] {
        &self.bldopt
    }

    pub fn source_sha256(&self) -> &[u8; 32] {
        &self.source_sha256
    }

    pub fn source_uri(&self) -> Option<&str> {
        self.source_uri.as_deref()
    }
}
