use countersign::image;
use countersign::source::{self, SourceError};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

// ------------------------------------------------------- building archives

enum Entry<'a> {
    File(&'a str, &'a [u8]),
    Executable(&'a str, &'a [u8]),
    Dir(&'a str),
    Symlink(&'a str, &'a str),
    Hardlink(&'a str, &'a str),
    Fifo(&'a str),
    /// What `git archive` writes first: a global header naming the commit.
    GitComment,
}

/// Write the path bytes straight into the header, so that names the `tar`
/// crate would refuse to produce (absolute, or with `..`) can be tested.
fn header(path: &str, kind: tar::EntryType, size: u64) -> tar::Header {
    let mut header = tar::Header::new_ustar();
    {
        let name = &mut header.as_old_mut().name;
        name[..path.len()].copy_from_slice(path.as_bytes());
    }
    header.set_entry_type(kind);
    header.set_size(size);
    header.set_mode(0o644);
    header.set_cksum();
    header
}

fn tar_bytes(entries: &[Entry]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for entry in entries {
        match entry {
            Entry::File(path, data) => builder
                .append(
                    &header(path, tar::EntryType::Regular, data.len() as u64),
                    *data,
                )
                .unwrap(),
            Entry::Executable(path, data) => {
                let mut h = header(path, tar::EntryType::Regular, data.len() as u64);
                h.set_mode(0o755);
                h.set_cksum();
                builder.append(&h, *data).unwrap()
            }
            Entry::Dir(path) => builder
                .append(&header(path, tar::EntryType::Directory, 0), &[][..])
                .unwrap(),
            Entry::Symlink(path, target) | Entry::Hardlink(path, target) => {
                let kind = if matches!(entry, Entry::Symlink(..)) {
                    tar::EntryType::Symlink
                } else {
                    tar::EntryType::Link
                };
                let mut h = header(path, kind, 0);
                h.as_old_mut().linkname[..target.len()].copy_from_slice(target.as_bytes());
                h.set_cksum();
                builder.append(&h, &[][..]).unwrap()
            }
            Entry::Fifo(path) => builder
                .append(&header(path, tar::EntryType::Fifo, 0), &[][..])
                .unwrap(),
            Entry::GitComment => {
                let data = b"52 comment=0123456789012345678901234567890123456789\n";
                builder
                    .append(
                        &header(
                            "pax_global_header",
                            tar::EntryType::XGlobalHeader,
                            data.len() as u64,
                        ),
                        &data[..],
                    )
                    .unwrap()
            }
        }
    }
    builder.into_inner().unwrap()
}

struct Case {
    dir: tempfile::TempDir,
}

impl Case {
    fn new() -> Self {
        Case {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn archive(&self, name: &str, entries: &[Entry]) -> PathBuf {
        let path = self.dir.path().join(name);
        let tar = tar_bytes(entries);
        if name.ends_with(".tar") {
            fs::write(&path, tar).unwrap();
        } else {
            let mut gz = flate2::write::GzEncoder::new(
                fs::File::create(&path).unwrap(),
                flate2::Compression::default(),
            );
            gz.write_all(&tar).unwrap();
            gz.finish().unwrap();
        }
        path
    }

    fn out_dir(&self) -> PathBuf {
        let path = self.dir.path().join("out");
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn unpack(&self, name: &str, entries: &[Entry]) -> Result<PathBuf, SourceError> {
        source::unpack(&self.archive(name, entries), &self.out_dir())
    }
}

// ------------------------------------------------------------------ hashing

#[test]
fn an_archive_whose_bytes_match_the_recipe_passes() {
    let case = Case::new();
    let path = case.dir.path().join("a.tar");
    fs::write(&path, b"abc").unwrap();
    let abc: [u8; 32] =
        hex::decode("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
            .unwrap()
            .try_into()
            .unwrap();

    assert_eq!(source::sha256_file(&path), Ok(abc));
    assert_eq!(source::check_hash(&path, &abc), Ok(()));
}

#[test]
fn an_archive_whose_bytes_differ_from_the_recipe_is_refused() {
    let case = Case::new();
    let path = case.dir.path().join("a.tar");
    fs::write(&path, b"abd").unwrap();
    let abc: [u8; 32] =
        hex::decode("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
            .unwrap()
            .try_into()
            .unwrap();

    assert!(matches!(
        source::check_hash(&path, &abc),
        Err(SourceError::WrongHash { .. })
    ));
}

// ---------------------------------------------------------------- unpacking

#[test]
fn a_well_formed_archive_unpacks_into_its_single_directory() {
    let case = Case::new();

    let top = case
        .unpack(
            "src.tar.gz",
            &[
                Entry::Dir("vault-1.0/"),
                Entry::File("vault-1.0/Cargo.toml", b"[package]"),
                Entry::File("vault-1.0/src/lib.rs", b"//"),
            ],
        )
        .unwrap();

    assert_eq!(top, case.out_dir().join("vault-1.0"));
    assert_eq!(fs::read(top.join("src/lib.rs")).unwrap(), b"//");
}

#[test]
fn plain_tar_and_tgz_are_accepted_too() {
    for name in ["src.tar", "src.tgz"] {
        let case = Case::new();
        let top = case.unpack(name, &[Entry::File("a/x", b"1")]).unwrap();
        assert_eq!(fs::read(top.join("x")).unwrap(), b"1", "{name}");
    }
}

#[test]
fn the_comment_git_archive_writes_is_not_counted_as_a_file() {
    let case = Case::new();
    let top = case
        .unpack("src.tar.gz", &[Entry::GitComment, Entry::File("a/x", b"1")])
        .unwrap();
    assert_eq!(top, case.out_dir().join("a"));
    assert!(!case.out_dir().join("pax_global_header").exists());
}

#[test]
fn an_archive_in_another_format_is_refused_by_name() {
    let case = Case::new();
    assert_eq!(
        case.unpack("src.zip", &[Entry::File("a/x", b"1")]),
        Err(SourceError::UnsupportedFormat("src.zip".to_string()))
    );
}

#[test]
fn files_at_the_top_level_break_the_single_directory_rule() {
    let case = Case::new();
    assert_eq!(
        case.unpack("src.tar", &[Entry::File("Cargo.toml", b"1")]),
        Err(SourceError::NotOneDirectory)
    );
}

#[test]
fn two_top_level_directories_break_the_single_directory_rule() {
    let case = Case::new();
    assert_eq!(
        case.unpack(
            "src.tar",
            &[Entry::File("a/x", b"1"), Entry::File("b/y", b"2")]
        ),
        Err(SourceError::NotOneDirectory)
    );
}

#[test]
fn an_empty_archive_breaks_the_single_directory_rule() {
    let case = Case::new();
    assert_eq!(
        case.unpack("src.tar", &[]),
        Err(SourceError::NotOneDirectory)
    );
}

#[test]
fn an_entry_that_climbs_out_of_the_archive_is_refused() {
    let case = Case::new();
    let result = case.unpack(
        "src.tar",
        &[
            Entry::File("a/x", b"1"),
            Entry::File("a/../../escaped", b"2"),
        ],
    );

    assert_eq!(
        result,
        Err(SourceError::UnsafePath("a/../../escaped".to_string()))
    );
    assert!(!case.dir.path().join("escaped").exists());
}

#[test]
fn an_entry_with_an_absolute_path_is_refused() {
    let case = Case::new();
    assert_eq!(
        case.unpack(
            "src.tar",
            &[Entry::File("/tmp/countersign-should-not-exist", b"2")]
        ),
        Err(SourceError::UnsafePath(
            "/tmp/countersign-should-not-exist".to_string()
        ))
    );
    assert!(!Path::new("/tmp/countersign-should-not-exist").exists());
}

#[test]
fn a_symlink_that_stays_inside_the_archive_is_kept() {
    let case = Case::new();
    let top = case
        .unpack(
            "src.tar",
            &[
                Entry::File("a/real/x", b"1"),
                Entry::Symlink("a/link/x", "../real/x"),
            ],
        )
        .unwrap();
    assert_eq!(fs::read(top.join("link/x")).unwrap(), b"1");
}

#[test]
fn a_symlink_that_points_outside_the_archive_is_refused() {
    let case = Case::new();
    assert_eq!(
        case.unpack(
            "src.tar",
            &[
                Entry::File("a/x", b"1"),
                Entry::Symlink("a/up", "../../outside")
            ]
        ),
        Err(SourceError::UnsafeLink("a/up -> ../../outside".to_string()))
    );
    let case = Case::new();
    assert_eq!(
        case.unpack("src.tar", &[Entry::Symlink("a/abs", "/etc/passwd")]),
        Err(SourceError::UnsafeLink("a/abs -> /etc/passwd".to_string()))
    );
}

#[test]
fn hard_links_and_special_files_are_refused() {
    let case = Case::new();
    assert_eq!(
        case.unpack(
            "src.tar",
            &[Entry::File("a/x", b"1"), Entry::Hardlink("a/y", "a/x")]
        ),
        Err(SourceError::UnsupportedEntry("a/y".to_string()))
    );
    let case = Case::new();
    assert_eq!(
        case.unpack("src.tar", &[Entry::Fifo("a/pipe")]),
        Err(SourceError::UnsupportedEntry("a/pipe".to_string()))
    );
}

/// Links are made only after every file is in place, so nothing is ever
/// written through one.
#[test]
fn an_entry_that_would_be_written_through_a_link_is_refused() {
    let case = Case::new();
    let result = case.unpack(
        "src.tar",
        &[
            Entry::Dir("a/real/"),
            Entry::Symlink("a/link", "real"),
            Entry::File("a/link/x", b"1"),
        ],
    );
    assert_eq!(result, Err(SourceError::UnsafePath("a/link".to_string())));
}

/// `a/d1/d2/l` points two levels up, at `a/s`. Read through it, the path
/// `l/../../escape` ends one level higher than it looks: outside the archive.
#[test]
fn links_cannot_be_chained_to_write_outside_the_archive() {
    let case = Case::new();
    let result = case.unpack(
        "src.tar",
        &[
            Entry::Dir("a/s/"),
            Entry::Dir("a/d1/d2/"),
            Entry::Symlink("a/d1/d2/l", "../../s"),
            Entry::Symlink("a/d1/d2/m", "l/../../escape"),
            Entry::File("a/d1/d2/m/x", b"1"),
        ],
    );

    assert_eq!(
        result,
        Err(SourceError::UnsafePath("a/d1/d2/m".to_string()))
    );
    assert!(!case.out_dir().join("escape").exists());
    assert!(!case.dir.path().join("escape").exists());
}

#[test]
fn an_archive_that_unpacks_to_more_than_the_limit_is_refused() {
    let case = Case::new();
    let block = vec![0u8; 4096];
    let archive = case.archive(
        "src.tar.gz",
        &[Entry::File("a/x", &block), Entry::File("a/y", &block)],
    );

    assert_eq!(
        source::unpack_within(&archive, &case.out_dir(), 6000),
        Err(SourceError::TooLarge)
    );

    let roomy = Case::new();
    assert!(source::unpack_within(&archive, &roomy.out_dir(), 9000).is_ok());
}

// ----------------------------------------------- handing over to the build

fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

/// The build image runs as a user of its own choosing. The official one runs
/// as uid 1000, which is the uid of whoever runs this tool only by accident.
#[test]
fn a_build_running_as_any_user_can_write_everywhere_in_the_source() {
    let case = Case::new();
    let top = case
        .unpack(
            "a.tar.gz",
            &[
                Entry::Dir("src/"),
                Entry::File("src/Cargo.toml", b"[package]"),
                Entry::File("src/deep/er/lib.rs", b"//"),
                Entry::Executable("src/configure", b"#!/bin/sh"),
            ],
        )
        .unwrap();

    source::open_to_any_user(&top).unwrap();

    for directory in ["", "deep", "deep/er"] {
        assert_eq!(mode(&top.join(directory)), 0o777, "{directory:?}");
    }
    assert_eq!(mode(&top.join("Cargo.toml")), 0o666);
    assert_eq!(mode(&top.join("deep/er/lib.rs")), 0o666);
    assert_eq!(mode(&top.join("configure")), 0o777);
}

#[test]
fn opening_the_source_changes_nothing_a_link_points_to() {
    use std::os::unix::fs::PermissionsExt;

    let case = Case::new();
    let private = case.dir.path().join("private");
    fs::write(&private, b"mine").unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o600)).unwrap();
    let top = case.unpack("a.tar", &[Entry::File("src/a", b"a")]).unwrap();
    std::os::unix::fs::symlink(&private, top.join("link")).unwrap();

    source::open_to_any_user(&top).unwrap();

    assert_eq!(mode(&private), 0o600);
}

// --------------------------------------------------------- what was built

fn tree(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, data) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    dir
}

fn names(found: &[(PathBuf, [u8; 32])]) -> Vec<String> {
    found
        .iter()
        .map(|(path, _)| path.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn wasm_files_are_found_wherever_they_are_and_listed_by_relative_path() {
    let dir = tree(&[
        ("a.wasm", b"1"),
        ("target/wasm32v1-none/release/b.wasm", b"2"),
        ("src/lib.rs", b"3"),
    ]);

    let found = source::wasm_files(dir.path()).unwrap();

    let paths: Vec<String> = found
        .keys()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(paths, ["a.wasm", "target/wasm32v1-none/release/b.wasm"]);
}

/// The reason for comparing before and after: an archive can carry a wasm
/// file. If the tool counted it, an archive could "reproduce" any wasm at all
/// just by containing it.
#[test]
fn a_wasm_that_was_already_in_the_archive_is_not_something_the_build_produced() {
    let dir = tree(&[("prebuilt/vault.wasm", b"shipped")]);
    let before = source::wasm_files(dir.path()).unwrap();
    fs::create_dir_all(dir.path().join("target/wasm32v1-none/release")).unwrap();
    fs::write(
        dir.path().join("target/wasm32v1-none/release/vault.wasm"),
        b"built",
    )
    .unwrap();
    let after = source::wasm_files(dir.path()).unwrap();

    let produced = source::produced(&before, &after);

    assert_eq!(
        names(&produced),
        ["target/wasm32v1-none/release/vault.wasm"]
    );
}

#[test]
fn a_wasm_the_build_overwrote_with_different_bytes_counts_as_produced() {
    let dir = tree(&[("out/vault.wasm", b"shipped")]);
    let before = source::wasm_files(dir.path()).unwrap();
    fs::write(dir.path().join("out/vault.wasm"), b"built").unwrap();
    let after = source::wasm_files(dir.path()).unwrap();

    assert_eq!(
        names(&source::produced(&before, &after)),
        ["out/vault.wasm"]
    );
}

/// A build can leave a link where a wasm should be. Following it would read
/// whatever file on this machine it points at.
#[test]
fn links_are_not_followed_when_looking_for_wasm_files() {
    let outside = tree(&[("secret.wasm", b"not part of the source")]);
    let dir = tree(&[("src/lib.rs", b"1")]);
    std::os::unix::fs::symlink(
        outside.path().join("secret.wasm"),
        dir.path().join("out.wasm"),
    )
    .unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("elsewhere")).unwrap();

    assert!(source::wasm_files(dir.path()).unwrap().is_empty());
}

#[test]
fn a_build_that_writes_no_wasm_produced_nothing() {
    let dir = tree(&[("src/lib.rs", b"1")]);
    let before = source::wasm_files(dir.path()).unwrap();
    assert!(source::produced(&before, &before).is_empty());
}

// ------------------------------------------------------------------- images

const DIGEST: &str = "@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb";

#[test]
fn the_repository_is_the_image_without_its_tag_and_digest() {
    assert_eq!(
        image::repository(&format!("docker.io/stellar/stellar-cli:30.0.1{DIGEST}")),
        "docker.io/stellar/stellar-cli"
    );
    assert_eq!(
        image::repository(&format!("docker.io/stellar/stellar-cli{DIGEST}")),
        "docker.io/stellar/stellar-cli"
    );
    assert_eq!(
        image::repository(&format!("localhost:5000/tools/build:v1{DIGEST}")),
        "localhost:5000/tools/build"
    );
    assert_eq!(
        image::repository(&format!("localhost:5000/build{DIGEST}")),
        "localhost:5000/build"
    );
}

#[test]
fn only_images_from_an_allowed_repository_may_be_run() {
    let allowed: Vec<String> = image::DEFAULT_SOURCES
        .iter()
        .map(|s| s.to_string())
        .collect();

    assert!(image::allowed(
        &format!("docker.io/stellar/stellar-cli:30.0.1{DIGEST}"),
        &allowed
    ));
    assert!(!image::allowed(
        &format!("docker.io/stellar/stellar-cli-evil:30.0.1{DIGEST}"),
        &allowed
    ));
    assert!(!image::allowed(
        &format!("docker.io/someone/stellar-cli{DIGEST}"),
        &allowed
    ));
    assert!(!image::allowed(
        &format!("evil.example/docker.io/stellar/stellar-cli{DIGEST}"),
        &allowed
    ));
}

#[test]
fn nothing_may_be_run_when_no_repository_is_allowed() {
    assert!(!image::allowed(
        &format!("docker.io/stellar/stellar-cli{DIGEST}"),
        &[]
    ));
}

/// `docker run` would read such a name as one of its own options.
#[test]
fn an_image_that_reads_as_a_command_line_option_may_not_be_run() {
    let image = format!("-v.example/x{DIGEST}");
    assert!(!image::allowed(&image, &["-v.example/x".to_string()]));
}
