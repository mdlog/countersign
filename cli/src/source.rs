//! Handling a source archive that came from somewhere else.
//!
//! The archive is named by the contract being checked, so everything in it is
//! treated as hostile: its bytes are hashed before anything is unpacked,
//! nothing is written outside the directory it is unpacked into, and no link
//! is ever followed.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The most an archive may unpack to.
pub const MAX_UNPACKED_BYTES: u64 = 1 << 30;

/// The most entries an archive may hold.
const MAX_ENTRIES: usize = 200_000;

#[derive(Debug, Eq, PartialEq)]
pub enum SourceError {
    Io(String),
    /// The archive's bytes do not hash to the recipe's `source_sha256`.
    WrongHash {
        expected: String,
        actual: String,
    },
    /// The file name does not end in `.tar`, `.tar.gz` or `.tgz`.
    UnsupportedFormat(String),
    /// SEP-58: the archive must hold its files in a single top-level directory.
    NotOneDirectory,
    /// An entry would be written outside the directory being unpacked into,
    /// or through a link.
    UnsafePath(String),
    /// A link points outside the archive's own directory.
    UnsafeLink(String),
    /// An entry is neither a file, a directory nor a symbolic link.
    UnsupportedEntry(String),
    /// The archive unpacks to more than the limit.
    TooLarge,
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceError::Io(why) => write!(f, "{why}"),
            SourceError::WrongHash { expected, actual } => write!(
                f,
                "the source archive is not the one the recipe names: its SHA-256 is {actual}, the recipe says {expected}"
            ),
            SourceError::UnsupportedFormat(name) => {
                write!(f, "{name}: only .tar, .tar.gz and .tgz archives are supported")
            }
            SourceError::NotOneDirectory => write!(
                f,
                "the source archive does not hold its files in a single top-level directory (SEP-58)"
            ),
            SourceError::UnsafePath(path) => {
                write!(f, "the source archive has an entry that would be written somewhere else: {path}")
            }
            SourceError::UnsafeLink(link) => {
                write!(f, "the source archive has a link that points outside it: {link}")
            }
            SourceError::UnsupportedEntry(path) => write!(
                f,
                "the source archive has an entry that is not a file, a directory or a symbolic link: {path}"
            ),
            SourceError::TooLarge => write!(f, "the source archive unpacks to more than the limit"),
        }
    }
}

fn io_error(context: &Path, error: io::Error) -> SourceError {
    SourceError::Io(format!("{}: {error}", context.display()))
}

pub fn sha256_file(path: &Path) -> Result<[u8; 32], SourceError> {
    let mut file = fs::File::open(path).map_err(|e| io_error(path, e))?;
    let mut hasher = Sha256::new();
    io::copy(&mut file, &mut hasher).map_err(|e| io_error(path, e))?;
    Ok(hasher.finalize().into())
}

/// Refuse an archive whose bytes are not the ones the recipe names.
pub fn check_hash(archive: &Path, expected: &[u8; 32]) -> Result<(), SourceError> {
    let actual = sha256_file(archive)?;
    if &actual != expected {
        return Err(SourceError::WrongHash {
            expected: hex::encode(expected),
            actual: hex::encode(actual),
        });
    }
    Ok(())
}

/// Unpack the archive into `into` and return its single top-level directory.
pub fn unpack(archive: &Path, into: &Path) -> Result<PathBuf, SourceError> {
    unpack_within(archive, into, MAX_UNPACKED_BYTES)
}

/// The parts of an entry's path, with `.` dropped. `None` for a path that is
/// absolute or climbs with `..`.
fn parts(path: &str) -> Option<Vec<&str>> {
    if path.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            part => parts.push(part),
        }
    }
    Some(parts)
}

/// Whether a link at `at` (its parts, link name last) pointing to `target`
/// stays under the archive's top-level directory, going by the text of the
/// two paths alone.
fn link_stays_inside(at: &[&str], target: &str) -> bool {
    if target.starts_with('/') {
        return false;
    }
    let mut position: Vec<&str> = at[..at.len() - 1].to_vec();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                position.pop();
                if position.is_empty() {
                    return false;
                }
            }
            part => position.push(part),
        }
    }
    true
}

/// As [`unpack`], with the size limit given.
pub fn unpack_within(archive: &Path, into: &Path, max_bytes: u64) -> Result<PathBuf, SourceError> {
    let name = archive
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let gzipped = if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        true
    } else if name.ends_with(".tar") {
        false
    } else {
        return Err(SourceError::UnsupportedFormat(name));
    };
    let file = fs::File::open(archive).map_err(|e| io_error(archive, e))?;
    let reader: Box<dyn Read> = if gzipped {
        Box::new(flate2::read::GzDecoder::new(file))
    } else {
        Box::new(file)
    };
    let mut tar = tar::Archive::new(reader);

    let mut top: Option<String> = None;
    let mut links: Vec<(String, PathBuf, String)> = Vec::new();
    let mut unpacked: u64 = 0;
    let mut count = 0usize;

    for entry in tar.entries().map_err(|e| io_error(archive, e))? {
        let mut entry = entry.map_err(|e| io_error(archive, e))?;
        let kind = entry.header().entry_type();
        if kind == tar::EntryType::XGlobalHeader {
            continue;
        }
        count += 1;
        if count > MAX_ENTRIES {
            return Err(SourceError::TooLarge);
        }

        let raw = entry.path_bytes().into_owned();
        let shown = String::from_utf8_lossy(&raw).into_owned();
        let Ok(path) = std::str::from_utf8(&raw) else {
            return Err(SourceError::UnsafePath(shown));
        };
        let Some(parts) = parts(path) else {
            return Err(SourceError::UnsafePath(shown));
        };
        let Some(first) = parts.first() else { continue };
        match &top {
            Some(top) if top != first => return Err(SourceError::NotOneDirectory),
            Some(_) => {}
            None => top = Some(first.to_string()),
        }
        if parts.len() == 1 && kind != tar::EntryType::Directory {
            return Err(SourceError::NotOneDirectory);
        }
        let destination = parts
            .iter()
            .fold(into.to_path_buf(), |path, part| path.join(part));

        match kind {
            tar::EntryType::Directory => {
                fs::create_dir_all(&destination).map_err(|e| io_error(&destination, e))?;
            }
            tar::EntryType::Regular | tar::EntryType::Continuous => {
                let size = entry.header().size().map_err(|e| io_error(archive, e))?;
                unpacked = unpacked.saturating_add(size);
                if unpacked > max_bytes {
                    return Err(SourceError::TooLarge);
                }
                let executable = entry
                    .header()
                    .mode()
                    .map(|mode| mode & 0o111 != 0)
                    .unwrap_or(false);
                if let Some(parent) = destination.parent() {
                    fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
                }
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&destination)
                    .map_err(|e| io_error(&destination, e))?;
                io::copy(&mut (&mut entry).take(size), &mut file)
                    .map_err(|e| io_error(&destination, e))?;
                if executable {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&destination, fs::Permissions::from_mode(0o755))
                        .map_err(|e| io_error(&destination, e))?;
                }
            }
            tar::EntryType::Symlink => {
                let target = entry
                    .link_name_bytes()
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                    .unwrap_or_default();
                if target.is_empty() || !link_stays_inside(&parts, &target) {
                    return Err(SourceError::UnsafeLink(format!("{shown} -> {target}")));
                }
                links.push((parts.join("/"), destination, target));
            }
            _ => return Err(SourceError::UnsupportedEntry(shown)),
        }
    }

    // Links go in last, when every file is already in place, so that no
    // entry can have been written through one.
    for (shown, destination, target) in links {
        if fs::symlink_metadata(&destination).is_ok() {
            return Err(SourceError::UnsafePath(shown));
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
        }
        std::os::unix::fs::symlink(&target, &destination).map_err(|e| io_error(&destination, e))?;
    }

    let top = top.ok_or(SourceError::NotOneDirectory)?;
    let top = into.join(top);
    if !fs::symlink_metadata(&top)
        .map(|m| m.is_dir())
        .unwrap_or(false)
    {
        return Err(SourceError::NotOneDirectory);
    }
    Ok(top)
}

/// Let any user read and write everything under `root`, so that the build
/// works whatever user the image runs as. A container's user is matched by
/// number against the files' owner; the official image runs as uid 1000, and
/// the person running this tool need not be.
///
/// The caller keeps `root` inside a directory only they can enter. Links are
/// not followed.
pub fn open_to_any_user(root: &Path) -> Result<(), SourceError> {
    use std::os::unix::fs::PermissionsExt;

    let found = fs::symlink_metadata(root).map_err(|e| io_error(root, e))?;
    let kind = found.file_type();
    if kind.is_dir() {
        for entry in fs::read_dir(root).map_err(|e| io_error(root, e))? {
            open_to_any_user(&entry.map_err(|e| io_error(root, e))?.path())?;
        }
    } else if !kind.is_file() {
        return Ok(());
    }
    let runnable = kind.is_dir() || found.permissions().mode() & 0o111 != 0;
    let mode = if runnable { 0o777 } else { 0o666 };
    fs::set_permissions(root, fs::Permissions::from_mode(mode)).map_err(|e| io_error(root, e))
}

/// Every `.wasm` file under `root`, by path relative to it, with its
/// SHA-256. Links are not followed.
pub fn wasm_files(root: &Path) -> Result<BTreeMap<PathBuf, [u8; 32]>, SourceError> {
    fn walk(
        root: &Path,
        dir: &Path,
        found: &mut BTreeMap<PathBuf, [u8; 32]>,
    ) -> Result<(), SourceError> {
        for entry in fs::read_dir(dir).map_err(|e| io_error(dir, e))? {
            let entry = entry.map_err(|e| io_error(dir, e))?;
            let path = entry.path();
            let kind = fs::symlink_metadata(&path)
                .map_err(|e| io_error(&path, e))?
                .file_type();
            if kind.is_dir() {
                walk(root, &path, found)?;
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "wasm") {
                let relative = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
                found.insert(relative, sha256_file(&path)?);
            }
        }
        Ok(())
    }
    let mut found = BTreeMap::new();
    walk(root, root, &mut found)?;
    Ok(found)
}

/// The wasm files a build wrote: those that are new, or whose bytes changed,
/// between two listings.
pub fn produced(
    before: &BTreeMap<PathBuf, [u8; 32]>,
    after: &BTreeMap<PathBuf, [u8; 32]>,
) -> Vec<(PathBuf, [u8; 32])> {
    after
        .iter()
        .filter(|(path, hash)| before.get(*path) != Some(*hash))
        .map(|(path, hash)| (path.clone(), *hash))
        .collect()
}
