//! Everything that happens in a container.
//!
//! The source is somebody else's, and building it runs code from it. So it is
//! built in a container without privileges, and without a network: the
//! dependencies its lock file names are fetched first, then the network is
//! taken away, and only then is anything compiled.

use crate::chain::words;
use crate::{say, Failure};
use clap::Args;
use countersign::recipe::Recipe;
use countersign::{image, meta, replay, source};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[derive(Args)]
pub struct Container {
    /// Program that runs containers.
    #[arg(long, env = "COUNTERSIGN_DOCKER", default_value = "docker")]
    pub docker: String,
    /// Also accept build images from this repository (repeatable).
    /// Without it only docker.io/stellar/stellar-cli is accepted.
    #[arg(long = "allow-image-source", value_name = "REPOSITORY")]
    pub allow: Vec<String>,
    /// Let the build itself use the network. Without it, a build that
    /// downloads anything but the dependencies in its lock file fails.
    #[arg(long)]
    pub online_build: bool,
    /// Keep the directory the build ran in, and print where it is.
    #[arg(long)]
    pub keep: bool,
}

/// One wasm file a build wrote.
pub struct Product {
    /// Its path inside the source directory.
    pub path: PathBuf,
    /// Where it is on this machine.
    pub file: PathBuf,
    pub hash: [u8; 32],
}

pub fn products_json(products: &[Product]) -> serde_json::Value {
    products
        .iter()
        .map(|p| json!({ "path": p.path.display().to_string(), "sha256": hex::encode(p.hash) }))
        .collect()
}

/// What a finished build gave.
pub struct Built {
    pub products: Vec<Product>,
    /// Files in the source that ran while it was being built.
    pub ran: Vec<String>,
}

/// A running container with the source in it. Removed when dropped.
struct Sandbox<'a> {
    docker: &'a str,
    id: String,
    toolchain: Option<String>,
}

impl Drop for Sandbox<'_> {
    fn drop(&mut self) {
        let _ = Command::new(self.docker)
            .args(["rm", "--force", &self.id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

impl<'a> Sandbox<'a> {
    fn start(docker: &'a str, bldimg: &str, source_dir: &Path) -> Result<Self, Failure> {
        let output = run(docker, &replay::start_arguments(bldimg, source_dir))?;
        if !output.status.success() {
            return Err(format!(
                "cannot start a container from {bldimg}:\n{}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let mut sandbox = Sandbox {
            docker,
            id: String::from_utf8_lossy(&output.stdout).trim().to_string(),
            toolchain: None,
        };
        sandbox.toolchain = sandbox.default_toolchain();
        Ok(sandbox)
    }

    /// Run a command and take what it prints.
    fn ask(&self, command: &[String]) -> Result<Output, Failure> {
        run(
            self.docker,
            &replay::exec_arguments(&self.id, self.toolchain.as_deref(), false, None, command),
        )
    }

    /// Run a command and show what it prints as it goes.
    fn show(
        &self,
        offline: bool,
        workdir: Option<&str>,
        command: &[String],
    ) -> Result<bool, Failure> {
        say(&format!("$ {}", command.join(" ")));
        let status = Command::new(self.docker)
            .args(replay::exec_arguments(
                &self.id,
                self.toolchain.as_deref(),
                offline,
                workdir,
                command,
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::from(std::io::stderr()))
            .stderr(Stdio::inherit())
            .status()
            .map_err(|e| format!("cannot run `{}`: {e}", self.docker))?;
        Ok(status.success())
    }

    /// The Rust toolchain the image uses by default, so that it can be pinned
    /// for the build (SEP-58, appendix A).
    fn default_toolchain(&self) -> Option<String> {
        let output = self.ask(&words(&["rustup", "default"])).ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let name = text.split_whitespace().next()?;
        let plain = name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        plain.then(|| name.to_string())
    }

    /// End the container, and with it everything the source may have left
    /// running. After this nothing can change the files it wrote. Unless it is
    /// certain that the container is gone, this is an error.
    fn stop(&self) -> Result<(), Failure> {
        let output = run(self.docker, &words(&["rm", "--force", &self.id]))?;
        let answer = String::from_utf8_lossy(&output.stderr);
        // One that ended by itself is as good.
        if output.status.success() || answer.to_lowercase().contains("no such container") {
            return Ok(());
        }
        Err(format!(
            "cannot stop the build's container, so its result cannot be trusted:\n{}",
            answer.trim()
        ))
    }

    /// Take the container off every network it is on, and make sure of it.
    fn unplug(&self) -> Result<(), Failure> {
        let networks = |sandbox: &Self| -> Result<Vec<String>, Failure> {
            let output = run(
                sandbox.docker,
                &words(&[
                    "inspect",
                    "--format",
                    "{{range $name, $_ := .NetworkSettings.Networks}}{{$name}} {{end}}",
                    &sandbox.id,
                ]),
            )?;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
            }
            Ok(String::from_utf8_lossy(&output.stdout)
                .split_whitespace()
                .map(str::to_string)
                .collect())
        };
        let cannot = |why: String| {
            format!(
                "cannot take the network away from the build ({why}). With --online-build it runs with the network, and could download code the source does not contain."
            )
        };
        for network in networks(self).map_err(cannot)? {
            let output = run(
                self.docker,
                &words(&["network", "disconnect", &network, &self.id]),
            )?;
            if !output.status.success() {
                return Err(cannot(
                    String::from_utf8_lossy(&output.stderr).trim().to_string(),
                ));
            }
        }
        match networks(self).map_err(cannot)?.as_slice() {
            [] => Ok(()),
            left => Err(cannot(format!("still connected to {}", left.join(", ")))),
        }
    }
}

fn run(docker: &str, arguments: &[String]) -> Result<Output, Failure> {
    Command::new(docker)
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run `{docker}`: {e}"))
}

/// The program an image runs, which is what a recipe's command is given to.
fn entry_point(docker: &str, bldimg: &str) -> Result<Vec<String>, Failure> {
    let output = run(
        docker,
        &words(&[
            "image",
            "inspect",
            "--format",
            "{{json .Config.Entrypoint}}",
            bldimg,
        ]),
    )?;
    serde_json::from_slice::<Option<Vec<String>>>(&output.stdout)
        .ok()
        .flatten()
        .filter(|program| !program.is_empty())
        .ok_or_else(|| format!("the build image {bldimg} names no program to run"))
}

/// Check the archive, unpack it into `work`, run the recipe's build in its
/// image, and return the wasm files the build wrote.
pub fn build(
    container: &Container,
    recipe: &Recipe,
    recorded: &[(String, String)],
    archive: &Path,
    work: &Path,
) -> Result<Built, Failure> {
    if !recipe.uses_default_command() {
        return Err(format!(
            "this recipe runs `{}`; this tool only replays `stellar contract build`",
            recipe.bldarg().join(" ")
        ));
    }
    let mut sources: Vec<String> = image::DEFAULT_SOURCES
        .iter()
        .map(|s| s.to_string())
        .collect();
    sources.extend(container.allow.iter().cloned());
    if !image::allowed(recipe.bldimg(), &sources) {
        return Err(format!(
            "the build image {} is not from a repository you accept ({}); add --allow-image-source {} only if you trust it to build honestly",
            recipe.bldimg(),
            sources.join(", "),
            image::repository(recipe.bldimg())
        ));
    }

    source::check_hash(archive, recipe.source_sha256()).map_err(|e| e.to_string())?;
    let top = source::unpack(archive, work).map_err(|e| e.to_string())?;
    // `work` is a directory only this user can enter, so this opens the source
    // to the container and to nobody else.
    source::open_to_any_user(&top).map_err(|e| e.to_string())?;

    say(&format!("building in {}", recipe.bldimg()));
    let sandbox = Sandbox::start(&container.docker, recipe.bldimg(), &top)?;

    // First, and only now, the network: download what the source depends on.
    // Nothing from the archive runs in this step.
    if !sandbox.show(
        false,
        Some(replay::FETCH_FROM),
        &replay::fetch_command(recipe),
    )? {
        return Err(
            "the dependencies of this source could not be fetched. That says nothing about the wasm, so there is no result to record."
                .to_string(),
        );
    }
    if !container.online_build {
        sandbox.unplug()?;
    }

    // A build that finds its output or bookkeeping directory already there
    // reuses what is in it instead of compiling. So ask the image's cargo
    // where this build writes, and refuse if that came with the archive.
    let asked = sandbox.ask(&replay::metadata_command(recipe))?;
    if !asked.status.success() {
        return Err(format!(
            "cargo in the build image cannot read this source:\n{}",
            String::from_utf8_lossy(&asked.stderr).trim()
        ));
    }
    let metadata = String::from_utf8_lossy(&asked.stdout);
    for directory in replay::cargo_directories(&metadata)? {
        if fs::symlink_metadata(top.join(&directory)).is_ok() {
            return Err(format!(
                "the source archive already contains the directory the build writes to ({}), so a build from it would not be a build from source",
                if directory.as_os_str().is_empty() { Path::new(".") } else { &directory }.display()
            ));
        }
    }
    let results = replay::result_directories(recipe, &metadata)?;
    let mut ran = replay::code_run_by_the_build(&metadata)?;
    ran.extend(
        replay::CARGO_CONFIGURATIONS
            .iter()
            .filter(|path| top.join(path).exists())
            .map(|path| path.to_string()),
    );
    if !ran.is_empty() {
        say(&format!(
            "note: this source has a say in what runs while it is built; read it too: {}",
            ran.join(", ")
        ));
    }

    let mut command = entry_point(&container.docker, recipe.bldimg())?;
    command.extend(replay::build_arguments(recipe, recorded));
    let before = source::wasm_files(&top).map_err(|e| e.to_string())?;
    let finished = sandbox.show(!container.online_build, None, &command)?;
    sandbox.stop()?;
    if !finished {
        return Err(format!(
            "the build did not finish. That says nothing about the wasm, so there is no result to record.{}",
            if container.online_build {
                ""
            } else {
                " It had no network; if it needs one, it does not build from its source alone (--online-build lets it)."
            }
        ));
    }

    // Of the wasm files the build wrote, the results are the ones the Stellar
    // CLI finished, where it puts them. Cargo's own copies are not, and
    // neither is a file that something in the source put somewhere else.
    let after = source::wasm_files(&top).map_err(|e| e.to_string())?;
    let mut products = Vec::new();
    for (path, hash) in source::produced(&before, &after) {
        if !results.iter().any(|dir| path.parent() == Some(dir)) {
            continue;
        }
        let file = top.join(&path);
        let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        if meta::entries(&bytes).is_ok_and(|entries| replay::written_by_the_cli(&entries)) {
            products.push(Product { path, file, hash });
        }
    }
    Ok(Built { products, ran })
}

/// Remove the working directory. A build that ran as another user leaves files
/// this user cannot delete; those are removed from inside a container.
pub fn clean_up(container: &Container, bldimg: &str, dir: tempfile::TempDir) {
    if container.keep {
        say(&format!("kept: {}", dir.keep().display()));
        return;
    }
    let path = dir.path().to_path_buf();
    if dir.close().is_ok() {
        return;
    }
    let _ = Command::new(&container.docker)
        .args(replay::removal_arguments(bldimg, &path))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if fs::remove_dir_all(&path).is_err() && path.exists() {
        say(&format!("note: could not remove {}", path.display()));
    }
}
