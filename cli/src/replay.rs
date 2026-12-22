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

/// How long a container may live, in seconds. A build that takes longer is
/// cut off, and a container nobody removed goes away by itself.
const LIFETIME: &str = "7200";

/// The arguments for `docker` that start the container everything else runs
/// in: the source directory mounted at `/source`, no privileges, and nothing
/// running yet.
pub fn start_arguments(bldimg: &str, source_dir: &Path) -> Vec<String> {
    [
        "run",
        "--detach",
        "--rm",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--pids-limit=4096",
        "--volume",
        &format!("{}:{MOUNT}", source_dir.display()),
        "--workdir",
        MOUNT,
        "--entrypoint",
        "sleep",
        bldimg,
        LIFETIME,
    ]
    .map(str::to_string)
    .to_vec()
}

/// The arguments for `docker` that run a command in that container. The
/// image's own Rust toolchain is named, so that a `rust-toolchain.toml` in the
/// source cannot switch it.
pub fn exec_arguments(
    container: &str,
    toolchain: Option<&str>,
    offline: bool,
    workdir: Option<&str>,
    command: &[String],
) -> Vec<String> {
    let mut arguments = vec!["exec".to_string()];
    if let Some(workdir) = workdir {
        arguments.push("--workdir".to_string());
        arguments.push(workdir.to_string());
    }
    if let Some(toolchain) = toolchain {
        arguments.push("--env".to_string());
        arguments.push(format!("RUSTUP_TOOLCHAIN={toolchain}"));
    }
    if offline {
        arguments.push("--env".to_string());
        arguments.push("CARGO_NET_OFFLINE=true".to_string());
    }
    arguments.push(container.to_string());
    arguments.extend(command.iter().cloned());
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

fn cargo(recipe: &Recipe, arguments: &[&str]) -> Vec<String> {
    let mut command = vec!["cargo".to_string()];
    command.extend(arguments.iter().map(|argument| argument.to_string()));
    if let Some(manifest) = manifest_path(recipe) {
        command.push(format!("--manifest-path={manifest}"));
    }
    command
}

/// The command that asks the image's cargo where the recipe's build will
/// write. Nothing is compiled, but a configuration in the source is read,
/// because it can move those places.
pub fn metadata_command(recipe: &Recipe) -> Vec<String> {
    cargo(recipe, &["metadata", "--format-version", "1", "--no-deps"])
}

/// The command that downloads what the source depends on, so that everything
/// after it can do without a network.
///
/// It has to be run from [`FETCH_FROM`]. Cargo reads its configuration from
/// the directory it is started in, and a configuration can name programs that
/// cargo runs even to download something. Started elsewhere, it never sees the
/// one in the archive, so nothing from the archive runs.
pub fn fetch_command(recipe: &Recipe) -> Vec<String> {
    let manifest = manifest_path(recipe).unwrap_or("Cargo.toml");
    let manifest = if manifest.starts_with('/') {
        manifest.to_string()
    } else {
        format!("{MOUNT}/{manifest}")
    };
    let mut command = vec!["cargo".to_string(), "fetch".to_string()];
    if recipe.bldopt().iter().any(|option| option == "--locked") {
        command.push("--locked".to_string());
    }
    command.push(format!("--manifest-path={manifest}"));
    command
}

/// A directory that is not in the source, nor above it with a configuration.
pub const FETCH_FROM: &str = "/";

/// Where cargo, started in the source directory, looks for a configuration.
pub const CARGO_CONFIGURATIONS: [&str; 2] = [".cargo/config.toml", ".cargo/config"];

fn parse(metadata: &str) -> Result<serde_json::Value, String> {
    serde_json::from_str(metadata).map_err(|e| format!("cargo's answer is not JSON: {e}"))
}

/// A path in the container, relative to the source directory. `None` when it
/// is outside the source.
fn inside_the_source(path: &str) -> Result<Option<PathBuf>, String> {
    let Some(inside) = path.strip_prefix(MOUNT) else {
        return Ok(None);
    };
    if !inside.is_empty() && !inside.starts_with('/') {
        return Ok(None);
    }
    let mut relative = PathBuf::new();
    for part in inside.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(format!("the build uses an odd directory: {path}")),
            part => relative.push(part),
        }
    }
    Ok(Some(relative))
}

fn target_directory(metadata: &serde_json::Value) -> Result<&str, String> {
    metadata["target_directory"]
        .as_str()
        .ok_or_else(|| "cargo's answer does not say where it builds".to_string())
}

/// The directories the Stellar CLI leaves its finished wasm files in,
/// relative to the source directory. A wasm file anywhere else was put there
/// by something in the source, not by the build command.
pub fn result_directories(recipe: &Recipe, metadata: &str) -> Result<Vec<PathBuf>, String> {
    let option = |name: &str| {
        recipe
            .bldopt()
            .iter()
            .find_map(|option| option.strip_prefix(name))
    };
    if let Some(directory) = option("--out-dir=") {
        let absolute = if directory.starts_with('/') {
            directory.to_string()
        } else {
            format!("{MOUNT}/{directory}")
        };
        return Ok(inside_the_source(&absolute)?.into_iter().collect());
    }
    let answer = parse(metadata)?;
    let Some(target) = inside_the_source(target_directory(&answer)?)? else {
        return Ok(Vec::new());
    };
    let profile = option("--profile=").unwrap_or("release");
    // Which of the two depends on the Rust version in the image.
    Ok(["wasm32v1-none", "wasm32-unknown-unknown"]
        .iter()
        .map(|triple| target.join(triple).join(profile))
        .collect())
}

/// Files in the source that run while it is being built: build scripts and
/// procedural macros. They can put anything into the result, so whoever reads
/// the source has to read them too. This lists the workspace's own, not those
/// of its dependencies.
pub fn code_run_by_the_build(metadata: &str) -> Result<Vec<String>, String> {
    let answer = parse(metadata)?;
    let mut files = Vec::new();
    for package in answer["packages"].as_array().into_iter().flatten() {
        for target in package["targets"].as_array().into_iter().flatten() {
            let runs = target["kind"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|kind| kind == "custom-build" || kind == "proc-macro");
            if let (true, Some(path)) = (runs, target["src_path"].as_str()) {
                files.push(match inside_the_source(path)? {
                    Some(inside) => inside.display().to_string(),
                    None => path.to_string(),
                });
            }
        }
    }
    Ok(files)
}

/// From cargo's answer: the directories the build writes its results and its
/// bookkeeping to, relative to the source directory. A build that finds
/// either already there would reuse what is in it instead of compiling, so
/// neither may come with the archive. Directories outside the source are left
/// out: nothing in the archive can be there.
pub fn cargo_directories(metadata: &str) -> Result<Vec<PathBuf>, String> {
    let answer = parse(metadata)?;
    let target = target_directory(&answer)?;
    // Older cargo keeps everything in the one directory.
    let build = answer["build_directory"].as_str().unwrap_or(target);

    let mut directories = Vec::new();
    for directory in [target, build] {
        if let Some(relative) = inside_the_source(directory)? {
            if !directories.contains(&relative) {
                directories.push(relative);
            }
        }
    }
    Ok(directories)
}
