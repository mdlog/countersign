//! Rebuilding a wasm from a recipe and comparing.

use crate::sandbox::{self, clean_up, products_json, Container};
use crate::{print_json, say, sha256, work_dir, Failure};
use clap::Args;
use countersign::recipe::Recipe;
use countersign::{meta, replay};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where a source archive comes from. Its hash is checked whatever the
/// answer, so none of these has to be trusted.
#[derive(Args)]
pub struct Source {
    /// The source archive, if you already have it. Otherwise it is downloaded
    /// from the recipe's source_uri (https only).
    #[arg(long, value_name = "ARCHIVE")]
    pub source: Option<PathBuf>,
    /// A directory of source archives, each named by its SHA-256
    /// (<hash>.tar.gz, .tgz or .tar). Looked in before downloading.
    #[arg(long, value_name = "DIR", conflicts_with = "source")]
    pub source_dir: Option<PathBuf>,
}

impl Source {
    fn archive(&self, recipe: &Recipe, work: &Path) -> Result<PathBuf, Failure> {
        if let Some(path) = &self.source {
            return Ok(path.clone());
        }
        let hash = hex::encode(recipe.source_sha256());
        if let Some(dir) = &self.source_dir {
            let kept = ["tar.gz", "tgz", "tar"]
                .iter()
                .map(|ending| dir.join(format!("{hash}.{ending}")))
                .find(|path| path.is_file());
            if let Some(path) = kept {
                return Ok(path);
            }
        }
        match recipe.source_uri() {
            Some(uri) => download(uri, work),
            None => Err(format!(
                "the recipe names no source_uri; pass the archive whose SHA-256 is {hash} with --source"
            )),
        }
    }
}

/// What a rebuild found.
pub struct Checked {
    pub wasm_hash: String,
    pub recipe: Recipe,
    /// The hash of what the build gave instead. `None`: exactly the wasm.
    pub got: Option<String>,
    built: Value,
    ran: Vec<String>,
}

impl Checked {
    pub fn reproduced(&self) -> bool {
        self.got.is_none()
    }

    pub fn recipe_id(&self) -> String {
        hex::encode(self.recipe.id())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "wasm_hash": self.wasm_hash,
            "recipe_id": self.recipe_id(),
            "recipe": self.recipe.to_json(),
            "outcome": if self.reproduced() { "reproduced" } else { "mismatch" },
            "built": self.built,
            "ran_during_build": self.ran,
        })
    }
}

/// The recipe a wasm records about itself.
pub fn recorded_recipe(wasm: &[u8]) -> Result<Recipe, Failure> {
    let entries = meta::entries(wasm).map_err(|e| e.to_string())?;
    Recipe::from_meta(&entries)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            "this wasm records no build recipe. If someone proposed one in the registry, name it with --recipe-id and --registry."
                .to_string()
        })
}

/// Follow a recipe and compare what it gives with `wasm`. An error means the
/// check could not be made, which says nothing about the wasm.
pub fn check(
    wasm: &[u8],
    recipe: &Recipe,
    source: &Source,
    artifact: Option<&Path>,
    container: &Container,
) -> Result<Checked, Failure> {
    let wasm_hash = hex::encode(sha256(wasm));
    let recipe_id = hex::encode(recipe.id());
    let entries = meta::entries(wasm).map_err(|e| e.to_string())?;
    say(&format!("wasm    {wasm_hash}"));
    say(&format!("recipe  {recipe_id}"));

    let work = work_dir()?;
    let built = (|| {
        let archive = source.archive(recipe, work.path())?;
        let unpacked = work.path().join("source");
        fs::create_dir(&unpacked).map_err(|e| e.to_string())?;
        sandbox::build(
            container,
            recipe,
            &replay::replayed_meta(&entries),
            &archive,
            &unpacked,
        )
    })();
    clean_up(container, recipe.bldimg(), work);
    let sandbox::Built { products, ran } = built?;

    let got = if products.iter().any(|p| hex::encode(p.hash) == wasm_hash) {
        say("REPRODUCED: the rebuild is byte-for-byte the wasm being checked");
        None
    } else {
        let chosen = match (artifact, products.as_slice()) {
            (Some(path), _) => products.iter().find(|p| p.path == path),
            (None, [only]) => Some(only),
            (None, _) => None,
        };
        let Some(product) = chosen else {
            print_json(&json!({
                "wasm_hash": wasm_hash,
                "recipe_id": recipe_id,
                "outcome": "unclear",
                "built": products_json(&products),
            }));
            return Err(format!(
                "the build wrote {} wasm files and none of them is the wasm being checked. Say which one to report with --artifact, or use a recipe that builds one contract.",
                products.len()
            ));
        };
        let hash = hex::encode(product.hash);
        say(&format!("MISMATCH: the rebuild has hash {hash}"));
        Some(hash)
    };
    Ok(Checked {
        wasm_hash,
        recipe: recipe.clone(),
        got,
        built: products_json(&products),
        ran,
    })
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
