//! Turning a recipe back into the command that was run.

use crate::recipe::Recipe;
use std::path::{Path, PathBuf};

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

/// The arguments for `docker` that delete everything in `dir`, whoever owns
/// it. Run as root, because what a build wrote belongs to the image's user.
pub fn removal_arguments(bldimg: &str, dir: &Path) -> Vec<String> {
    let volume = format!("{}:/work", dir.display());
    [
        "run",
        "--rm",
        "--user",
        "0",
        "--volume",
        &volume,
        "--entrypoint",
        "find",
        bldimg,
        "/work",
        "-mindepth",
        "1",
        "-delete",
    ]
    .map(str::to_string)
    .to_vec()
}

/// Whether a wasm with these metadata entries was finished by the Stellar
/// CLI. Cargo leaves its own copy of each wasm under its build directory;
/// only the copy the CLI finishes carries the CLI's version.
pub fn written_by_the_cli(entries: &[(String, String)]) -> bool {
    entries.iter().any(|(key, _)| key == "cliver")
}

/// The `--manifest-path` among the recipe's options, if it has one.
pub fn manifest_path(recipe: &Recipe) -> Option<&str> {
    recipe
        .bldopt()
        .iter()
        .find_map(|option| option.strip_prefix("--manifest-path="))
}

/// The arguments for `docker` that ask the image's cargo where the recipe's
/// build will write. Nothing from the source is compiled or run by this.
pub fn metadata_arguments(
    recipe: &Recipe,
    source_dir: &Path,
    toolchain: Option<&str>,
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
    arguments.extend(["--entrypoint", "cargo"].map(str::to_string));
    arguments.push(recipe.bldimg().to_string());
    arguments.extend(["metadata", "--format-version", "1", "--no-deps"].map(str::to_string));
    if let Some(manifest) = manifest_path(recipe) {
        arguments.push(format!("--manifest-path={manifest}"));
    }
    arguments
}

/// From cargo's answer: the directories the build writes its results and its
/// bookkeeping to, relative to the source directory. A build that finds
/// either already there would reuse what is in it instead of compiling, so
/// neither may come with the archive. Directories outside the source are left
/// out: nothing in the archive can be there.
pub fn cargo_directories(metadata: &str) -> Result<Vec<PathBuf>, String> {
    let answer: serde_json::Value =
        serde_json::from_str(metadata).map_err(|e| format!("cargo's answer is not JSON: {e}"))?;
    let target = answer["target_directory"]
        .as_str()
        .ok_or("cargo's answer does not say where it builds")?;
    // Older cargo keeps everything in the one directory.
    let build = answer["build_directory"].as_str().unwrap_or(target);

    let mut directories = Vec::new();
    for directory in [target, build] {
        let Some(inside) = directory.strip_prefix(MOUNT) else {
            continue;
        };
        if !inside.is_empty() && !inside.starts_with('/') {
            continue;
        }
        let mut relative = PathBuf::new();
        for part in inside.split('/') {
            match part {
                "" | "." => {}
                ".." => return Err(format!("cargo reports an odd build directory: {directory}")),
                part => relative.push(part),
            }
        }
        if !directories.contains(&relative) {
            directories.push(relative);
        }
    }
    Ok(directories)
}
