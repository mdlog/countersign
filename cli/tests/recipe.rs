use countersign::meta;
use countersign::recipe::{Recipe, RecipeError};
use countersign::replay;
use std::path::Path;

const IMAGE: &str = "docker.io/stellar/stellar-cli:30.0.1@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb";
const SOURCE: &str = "0101010101010101010101010101010101010101010101010101010101010101";

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| v.to_string()).collect()
}

fn pairs(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn recipe(bldarg: &[&str], bldopt: &[&str]) -> Recipe {
    Recipe::new(IMAGE, &strings(bldarg), &strings(bldopt), SOURCE, None).unwrap()
}

// ------------------------------------------------------------ canonical form

#[test]
fn build_options_are_stored_sorted_and_without_repeats() {
    let r = recipe(
        &[],
        &["--package=vault", "--locked", "--features=v2", "--locked"],
    );
    assert_eq!(
        r.bldopt(),
        strings(&["--features=v2", "--locked", "--package=vault"])
    );
}

#[test]
fn the_default_build_arguments_are_stored_as_none() {
    let r = recipe(&["contract", "build"], &[]);
    assert!(r.bldarg().is_empty());
}

#[test]
fn other_build_arguments_keep_their_order() {
    let r = recipe(&["cargo", "build"], &[]);
    assert_eq!(r.bldarg(), strings(&["cargo", "build"]));
}

#[test]
fn recipes_that_differ_only_in_option_order_are_the_same_recipe() {
    assert_eq!(recipe(&[], &["--a", "--b"]), recipe(&[], &["--b", "--a"]));
    assert_eq!(
        recipe(&[], &["--a", "--b"]).id(),
        recipe(&[], &["--b", "--a"]).id()
    );
}

// ---------------------------------------------------------------- rejecting

#[test]
fn a_recipe_needs_a_digest_pinned_image_with_a_registry_host() {
    let short = "stellar/stellar-cli@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb";
    assert_eq!(
        Recipe::new(short, &[], &[], SOURCE, None),
        Err(RecipeError::Malformed {
            field: "bldimg",
            value: short.to_string()
        })
    );
}

#[test]
fn a_recipe_needs_a_64_digit_lowercase_source_hash() {
    assert_eq!(
        Recipe::new(IMAGE, &[], &[], "ABCD", None),
        Err(RecipeError::Malformed {
            field: "source_sha256",
            value: "ABCD".to_string()
        })
    );
}

#[test]
fn malformed_options_arguments_and_uris_are_named_in_the_error() {
    assert_eq!(
        Recipe::new(IMAGE, &[], &strings(&["-v"]), SOURCE, None),
        Err(RecipeError::Malformed {
            field: "bldopt",
            value: "-v".to_string()
        })
    );
    assert_eq!(
        Recipe::new(IMAGE, &strings(&[""]), &[], SOURCE, None),
        Err(RecipeError::Malformed {
            field: "bldarg",
            value: String::new()
        })
    );
    assert_eq!(
        Recipe::new(IMAGE, &[], &[], SOURCE, Some("example.com/x.tar.gz")),
        Err(RecipeError::Malformed {
            field: "source_uri",
            value: "example.com/x.tar.gz".to_string()
        })
    );
}

#[test]
fn values_longer_than_the_registry_stores_are_rejected() {
    let long_option = format!("--features={}", "a".repeat(300));
    assert_eq!(
        Recipe::new(IMAGE, &[], std::slice::from_ref(&long_option), SOURCE, None),
        Err(RecipeError::TooLong {
            field: "bldopt",
            value: long_option
        })
    );
    let long_uri = format!("https://{}", "a".repeat(600));
    assert_eq!(
        Recipe::new(IMAGE, &[], &[], SOURCE, Some(&long_uri)),
        Err(RecipeError::TooLong {
            field: "source_uri",
            value: long_uri
        })
    );
}

#[test]
fn more_entries_than_the_registry_stores_are_rejected() {
    let options: Vec<String> = (0..33).map(|i| format!("--opt{i:02}")).collect();
    assert_eq!(
        Recipe::new(IMAGE, &[], &options, SOURCE, None),
        Err(RecipeError::TooMany("bldopt"))
    );
    let arguments: Vec<String> = (0..17).map(|i| format!("arg{i}")).collect();
    assert_eq!(
        Recipe::new(IMAGE, &arguments, &[], SOURCE, None),
        Err(RecipeError::TooMany("bldarg"))
    );
}

#[test]
fn the_limits_are_the_registrys_limits() {
    use countersign::recipe::{MAX_BLDARG, MAX_BLDOPT, MAX_URI_LEN, MAX_VALUE_LEN};
    assert_eq!(MAX_BLDARG as u32, countersign_interface::MAX_BLDARG);
    assert_eq!(MAX_BLDOPT as u32, countersign_interface::MAX_BLDOPT);
    assert_eq!(MAX_VALUE_LEN as u32, countersign_interface::MAX_VALUE_LEN);
    assert_eq!(MAX_URI_LEN as u32, countersign_interface::MAX_URI_LEN);
}

// ----------------------------------------------------------------------- id

/// `fixtures/recipe_ids.json` holds ids computed by the registry contract.
#[test]
fn the_id_computed_here_is_the_id_the_registry_computes() {
    let file: serde_json::Value =
        serde_json::from_str(include_str!("../../fixtures/recipe_ids.json")).unwrap();
    let vectors = file["vectors"].as_array().unwrap();
    assert!(vectors.len() >= 3);
    for vector in vectors {
        let recipe = Recipe::from_json(&vector["recipe"]).unwrap();
        assert_eq!(
            hex::encode(recipe.id()),
            vector["id"].as_str().unwrap(),
            "{}",
            vector["recipe"]
        );
    }
}

#[test]
fn a_recipe_survives_a_round_trip_through_json() {
    let r = Recipe::new(
        IMAGE,
        &strings(&["cargo", "build"]),
        &strings(&["--locked"]),
        SOURCE,
        Some("https://example.com/a.tar.gz"),
    )
    .unwrap();
    assert_eq!(Recipe::from_json(&r.to_json()), Ok(r));
}

#[test]
fn json_for_the_registry_writes_an_absent_uri_as_null_and_the_hash_as_hex() {
    let json = recipe(&[], &["--locked"]).to_json();
    assert_eq!(
        json,
        serde_json::json!({
            "bldarg": [],
            "bldimg": IMAGE,
            "bldopt": ["--locked"],
            "source_sha256": SOURCE,
            "source_uri": null,
        })
    );
}

// ----------------------------------------------------------------- metadata

#[test]
fn metadata_entries_are_read_in_the_order_they_were_recorded() {
    let wasm = include_bytes!("../../fixtures/probe_meta.wasm");

    let entries = meta::entries(wasm).unwrap();

    let keys: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "rsver",
            "rssdkver",
            "cliver",
            "bldimg",
            "bldopt",
            "bldopt",
            "note",
            "source_uri",
            "source_sha256"
        ]
    );
    assert_eq!(entries[4].1, "--locked");
    assert_eq!(entries[5].1, "--features=v2");
    assert_eq!(entries[6].1, "hello");
}

#[test]
fn a_file_that_is_not_wasm_is_reported_as_such() {
    assert!(matches!(
        meta::entries(b"not wasm at all"),
        Err(meta::MetaError::NotWasm(_))
    ));
}

#[test]
fn a_recipe_is_read_from_a_wasm_that_records_one() {
    let wasm = include_bytes!("../../fixtures/probe_meta.wasm");

    let recipe = Recipe::from_meta(&meta::entries(wasm).unwrap())
        .unwrap()
        .unwrap();

    assert_eq!(recipe.bldimg(), IMAGE);
    assert_eq!(recipe.bldopt(), strings(&["--features=v2", "--locked"]));
    assert!(recipe.bldarg().is_empty());
    assert_eq!(hex::encode(recipe.source_sha256()), "02".repeat(32));
    assert_eq!(
        recipe.source_uri(),
        Some("https://example.com/probe-0.0.0.tar.gz")
    );
}

#[test]
fn a_wasm_that_records_no_sep58_fields_has_no_recipe() {
    let wasm = include_bytes!("../../fixtures/probe_v1.wasm");
    assert_eq!(Recipe::from_meta(&meta::entries(wasm).unwrap()), Ok(None));
}

#[test]
fn a_wasm_that_records_only_part_of_a_recipe_is_an_error() {
    let no_image = pairs(&[("bldopt", "--locked"), ("source_sha256", SOURCE)]);
    assert_eq!(
        Recipe::from_meta(&no_image),
        Err(RecipeError::Missing("bldimg"))
    );

    let no_source = pairs(&[("bldimg", IMAGE)]);
    assert_eq!(
        Recipe::from_meta(&no_source),
        Err(RecipeError::Missing("source_sha256"))
    );
}

#[test]
fn a_field_that_can_only_appear_once_may_not_be_recorded_twice() {
    let twice = pairs(&[
        ("bldimg", IMAGE),
        ("bldimg", IMAGE),
        ("source_sha256", SOURCE),
    ]);
    assert_eq!(
        Recipe::from_meta(&twice),
        Err(RecipeError::Repeated("bldimg"))
    );
}

// ------------------------------------------------------------------- replay

#[test]
fn the_default_command_is_contract_build_followed_by_the_options() {
    let r = recipe(&[], &["--locked", "--package=vault"]);
    assert_eq!(
        r.command(),
        strings(&["contract", "build", "--locked", "--package=vault"])
    );
}

#[test]
fn recorded_build_arguments_replace_the_default_command() {
    let r = recipe(&["cargo", "build"], &["--release"]);
    assert_eq!(r.command(), strings(&["cargo", "build", "--release"]));
}

#[test]
fn entries_the_toolchain_writes_by_itself_are_not_replayed() {
    let entries = pairs(&[
        ("rsver", "1.92.0"),
        ("rssdkver", "30.0.0#abc"),
        ("cliver", "30.0.1#def"),
        ("bldimg", IMAGE),
        ("note", "hello"),
    ]);
    assert_eq!(
        replay::replayed_meta(&entries),
        pairs(&[("bldimg", IMAGE), ("note", "hello")])
    );
}

/// SEP-58, appendix A: the verifier passes "every recorded field back through
/// `--meta` so the rebuilt `contractmetav0` section is byte-identical".
#[test]
fn every_recorded_entry_is_passed_back_in_its_recorded_order() {
    let r = recipe(&[], &["--locked"]);
    let meta = pairs(&[
        ("bldimg", IMAGE),
        ("bldopt", "--locked"),
        ("note", "hello"),
        ("source_sha256", SOURCE),
    ]);

    let arguments = replay::build_arguments(&r, &meta);

    assert_eq!(
        arguments,
        strings(&[
            "contract",
            "build",
            "--locked",
            "--meta",
            &format!("bldimg={IMAGE}"),
            "--meta",
            "bldopt=--locked",
            "--meta",
            "note=hello",
            "--meta",
            &format!("source_sha256={SOURCE}"),
        ])
    );
}

#[test]
fn a_wasm_with_no_recorded_entries_is_rebuilt_with_the_bare_command() {
    let r = recipe(&[], &["--locked"]);
    assert_eq!(
        replay::build_arguments(&r, &[]),
        strings(&["contract", "build", "--locked"])
    );
}

/// SEP-58: "It is reasonable for a verifier to support only a subset of build
/// arguments". This tool replays `stellar contract build` and nothing else.
#[test]
fn only_the_default_command_is_one_this_tool_rebuilds() {
    assert!(recipe(&[], &["--locked"]).uses_default_command());
    assert!(recipe(&["contract", "build"], &[]).uses_default_command());
    assert!(!recipe(&["cargo", "build"], &[]).uses_default_command());
    assert!(!recipe(&["keys", "ls"], &[]).uses_default_command());
}

/// One container does the whole job: it fetches the
/// dependencies, loses its network, is asked where the build will write, and
/// builds.
#[test]
fn the_container_gets_the_source_at_slash_source_and_no_privileges() {
    let arguments = replay::start_arguments(IMAGE, Path::new("/tmp/src/vault-1.0"));

    assert_eq!(
        arguments,
        strings(&[
            "run",
            "--detach",
            "--rm",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--pids-limit=4096",
            "--volume",
            "/tmp/src/vault-1.0:/source",
            "--workdir",
            "/source",
            "--entrypoint",
            "sleep",
            IMAGE,
            "7200",
        ])
    );
}

#[test]
fn commands_run_with_the_images_own_toolchain_named() {
    let build = strings(&["stellar", "contract", "build", "--locked"]);

    assert_eq!(
        replay::exec_arguments(
            "c0ffee",
            Some("1.100.1-x86_64-unknown-linux-gnu"),
            false,
            None,
            &build
        ),
        strings(&[
            "exec",
            "--env",
            "RUSTUP_TOOLCHAIN=1.100.1-x86_64-unknown-linux-gnu",
            "c0ffee",
            "stellar",
            "contract",
            "build",
            "--locked",
        ])
    );
}

#[test]
fn an_image_without_rustup_is_run_without_a_toolchain_override() {
    assert_eq!(
        replay::exec_arguments("c0ffee", None, false, Some("/"), &strings(&["cargo"])),
        strings(&["exec", "--workdir", "/", "c0ffee", "cargo"])
    );
}

/// Cargo is told there is no network, so that it uses what was fetched
/// instead of failing to look for something newer.
#[test]
fn a_build_without_a_network_tells_cargo_so() {
    assert_eq!(
        replay::exec_arguments("c0ffee", None, true, None, &strings(&["stellar"])),
        strings(&[
            "exec",
            "--env",
            "CARGO_NET_OFFLINE=true",
            "c0ffee",
            "stellar"
        ])
    );
}

#[test]
fn dependencies_are_fetched_for_the_recipes_manifest_and_lock_file() {
    assert_eq!(
        replay::fetch_command(&recipe(
            &[],
            &["--locked", "--manifest-path=contracts/foo/Cargo.toml"]
        )),
        strings(&[
            "cargo",
            "fetch",
            "--locked",
            "--manifest-path=/source/contracts/foo/Cargo.toml"
        ])
    );
    assert_eq!(
        replay::fetch_command(&recipe(&[], &["--package=foo"])),
        strings(&["cargo", "fetch", "--manifest-path=/source/Cargo.toml"])
    );
}

/// What the build wrote belongs to the image's user, in directories only that
/// user may change. Neither the person running the tool nor the image's own
/// user can be relied on to be allowed to delete it all; root in a container
/// is.
#[test]
fn the_working_directory_is_emptied_as_root_whatever_user_the_image_runs_as() {
    let arguments = replay::removal_arguments(IMAGE, Path::new("/tmp/countersign-x"));

    assert_eq!(
        arguments,
        strings(&[
            "run",
            "--rm",
            "--user",
            "0",
            "--volume",
            "/tmp/countersign-x:/work",
            "--entrypoint",
            "find",
            IMAGE,
            "/work",
            "-mindepth",
            "1",
            "-delete",
        ])
    );
}

// ------------------------------------------------- what the build wrote where

/// Cargo leaves its own copy of the wasm somewhere under its build directory;
/// where exactly changes between cargo versions. The copy the Stellar CLI
/// finishes is the one that carries the CLI's version.
#[test]
fn a_wasm_the_stellar_cli_finished_is_told_from_one_cargo_left_behind() {
    let finished = meta::entries(include_bytes!("../../fixtures/probe_meta.wasm")).unwrap();
    assert!(replay::written_by_the_cli(&finished));

    let left_behind = pairs(&[("rsver", "1.100.1"), ("rssdkver", "30.0.0#414dd7dd")]);
    assert!(!replay::written_by_the_cli(&left_behind));
    assert!(!replay::written_by_the_cli(&[]));
}

#[test]
fn the_manifest_a_recipe_names_is_found_among_its_options() {
    let named = recipe(
        &[],
        &["--locked", "--manifest-path=contracts/foo/Cargo.toml"],
    );
    assert_eq!(
        replay::manifest_path(&named),
        Some("contracts/foo/Cargo.toml")
    );
    assert_eq!(
        replay::manifest_path(&recipe(&[], &["--locked", "--package=foo"])),
        None
    );
}

#[test]
fn cargo_is_asked_where_it_builds_with_the_recipes_manifest() {
    let r = recipe(
        &[],
        &["--locked", "--manifest-path=contracts/foo/Cargo.toml"],
    );

    assert_eq!(
        replay::metadata_command(&r),
        strings(&[
            "cargo",
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path=contracts/foo/Cargo.toml",
        ])
    );
}

fn directories(json: &str) -> Result<Vec<String>, String> {
    replay::cargo_directories(json).map(|dirs| {
        dirs.iter()
            .map(|dir| dir.to_string_lossy().into_owned())
            .collect()
    })
}

#[test]
fn the_directories_cargo_builds_in_are_given_relative_to_the_source() {
    let usual = r#"{"target_directory":"/source/target","build_directory":"/source/target","workspace_root":"/source"}"#;
    assert_eq!(directories(usual), Ok(strings(&["target"])));

    let split = r#"{"target_directory":"/source/out","build_directory":"/source/deep/cache"}"#;
    assert_eq!(directories(split), Ok(strings(&["out", "deep/cache"])));

    let older_cargo = r#"{"target_directory":"/source/contracts/foo/target"}"#;
    assert_eq!(
        directories(older_cargo),
        Ok(strings(&["contracts/foo/target"]))
    );
}

/// A directory outside the mount cannot have come with the archive.
#[test]
fn a_build_directory_outside_the_source_is_not_one_to_check() {
    let outside = r#"{"target_directory":"/source/target","build_directory":"/tmp/elsewhere"}"#;
    assert_eq!(directories(outside), Ok(strings(&["target"])));

    let lookalike = r#"{"target_directory":"/sourcery/target"}"#;
    assert_eq!(directories(lookalike), Ok(strings(&[])));
}

/// Building straight into the source directory: it exists, so it is refused
/// like any other directory that came with the archive.
#[test]
fn the_source_directory_itself_counts_as_a_directory_to_check() {
    let itself = r#"{"target_directory":"/source"}"#;
    assert_eq!(directories(itself), Ok(strings(&[""])));
}

#[test]
fn an_answer_from_cargo_that_cannot_be_read_is_an_error() {
    assert!(directories("not json").is_err());
    assert!(directories(r#"{"build_directory":"/source/target"}"#).is_err());
    assert!(directories(r#"{"target_directory":"/source/a/../../etc"}"#).is_err());
}

fn results(options: &[&str], json: &str) -> Vec<String> {
    replay::result_directories(&recipe(&[], options), json)
        .unwrap()
        .iter()
        .map(|dir| dir.to_string_lossy().into_owned())
        .collect()
}

const METADATA: &str = r#"{"target_directory":"/source/target"}"#;

/// A build script can write a wasm file anywhere. Only what is where the
/// Stellar CLI puts its results is a result.
#[test]
fn results_are_looked_for_where_the_stellar_cli_puts_them() {
    assert_eq!(
        results(&["--locked"], METADATA),
        strings(&[
            "target/wasm32v1-none/release",
            "target/wasm32-unknown-unknown/release"
        ])
    );
    assert_eq!(
        results(&["--profile=release-with-logs"], METADATA),
        strings(&[
            "target/wasm32v1-none/release-with-logs",
            "target/wasm32-unknown-unknown/release-with-logs"
        ])
    );
}

#[test]
fn an_output_directory_in_the_recipe_is_where_the_results_are() {
    assert_eq!(results(&["--out-dir=dist"], METADATA), strings(&["dist"]));
    assert_eq!(
        results(&["--out-dir=./dist/wasm/"], METADATA),
        strings(&["dist/wasm"])
    );
    assert_eq!(
        results(&["--out-dir=/source/dist"], METADATA),
        strings(&["dist"])
    );
}

/// Nothing outside the mount can be read back, so there is no result there.
#[test]
fn results_outside_the_source_are_not_looked_for() {
    assert!(results(&["--out-dir=/tmp/dist"], METADATA).is_empty());
    assert!(results(&["--locked"], r#"{"target_directory":"/tmp/target"}"#).is_empty());
    let climbing = recipe(&[], &["--out-dir=../dist"]);
    assert!(replay::result_directories(&climbing, METADATA).is_err());
}

/// A person deciding whether to believe the source has to read these first:
/// they run while it is being built and can write anything into the result.
#[test]
fn code_the_source_runs_while_it_is_built_is_listed() {
    let metadata = r#"{"target_directory":"/source/target","packages":[
        {"name":"vault","targets":[
            {"kind":["cdylib","rlib"],"src_path":"/source/contracts/vault/src/lib.rs"},
            {"kind":["custom-build"],"src_path":"/source/contracts/vault/build.rs"}]},
        {"name":"macros","targets":[{"kind":["proc-macro"],"src_path":"/source/macros/src/lib.rs"}]}]}"#;
    assert_eq!(
        replay::code_run_by_the_build(metadata).unwrap(),
        strings(&["contracts/vault/build.rs", "macros/src/lib.rs"])
    );
    assert!(replay::code_run_by_the_build(METADATA).unwrap().is_empty());
}
