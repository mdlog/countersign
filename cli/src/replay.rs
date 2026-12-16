//! Turning a recipe back into the command that was run.

use crate::recipe::Recipe;
use std::path::Path;

/// Where SEP-58 has the source mounted in the build image.
const MOUNT: &str = "/source";

/// Entries the SDK and the CLI write on every build. They are not passed
/// back: the rebuild writes its own, and a different toolchain shows up as a
/// different wasm, which is the point.
const WRITTEN_BY_THE_TOOLCHAIN: [&str; 3] = ["rsver", "rssdkver", "cliver"];

/// The recorded entries a rebuild has to pass back with `--meta`, so that the
/// rebuilt wasm carries the same metadata, byte for byte.
pub fn replayed_meta(entries: &[(String, String)]) -> Vec<(String, String)> {
    entries
        .iter()
        .filter(|(key, _)| !WRITTEN_BY_THE_TOOLCHAIN.contains(&key.as_str()))
        .cloned()
        .collect()
}

/// The arguments for the image's entry point: the recipe's command, then each
/// metadata entry in its recorded order.
pub fn build_arguments(recipe: &Recipe, meta: &[(String, String)]) -> Vec<String> {
    let mut arguments = recipe.command();
    for (key, value) in meta {
        arguments.push("--meta".to_string());
        arguments.push(format!("{key}={value}"));
    }
    arguments
}

/// The arguments for `docker`: the source directory mounted at `/source`, the
/// image's own Rust toolchain named so that a `rust-toolchain.toml` in the
/// source cannot switch it, then the image and the build arguments.
pub fn docker_arguments(
    recipe: &Recipe,
    source_dir: &Path,
    toolchain: Option<&str>,
    build_arguments: &[String],
) -> Vec<String> {
    let mut arguments = vec![
        "run".to_string(),
        "--rm".to_string(),
        "--volume".to_string(),
        format!("{}:{MOUNT}", source_dir.display()),
        "--workdir".to_string(),
        MOUNT.to_string(),
    ];
    if let Some(toolchain) = toolchain {
        arguments.push("--env".to_string());
        arguments.push(format!("RUSTUP_TOOLCHAIN={toolchain}"));
    }
    arguments.push(recipe.bldimg().to_string());
    arguments.extend(build_arguments.iter().cloned());
    arguments
}
