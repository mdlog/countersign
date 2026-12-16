//! The matchers in this crate are hand-written so that they can run inside a
//! contract. These tests hold them to the regular expressions printed in
//! SEP-58 v0.6.0, copied here character for character.
//!
//! One deliberate narrowing: SEP-58 says "Values are ASCII strings", so the
//! matchers reject every byte outside printable ASCII, even where a regex
//! class such as `[^\s@/]` would let it through. The oracle below applies the
//! same narrowing before it asks the regex.

use proptest::prelude::*;
use regex::Regex;

// SEP-58 section 1, "Build environment fields", and section 2, "Source
// identification fields". The table in the SEP writes `|` as `&#124;`.
const BLDIMG: &str = r"^(?:localhost(?::\d+)?|[^\s@/]*[.:][^\s@/]*)/[^\s@]+@sha256:[0-9a-f]{64}$";
const BLDOPT: &str = r"^--[A-Za-z][A-Za-z0-9_-]*(=.+)?$";
const BLDARG: &str = r"^.+$";
const SOURCE_SHA256: &str = r"^[0-9a-f]{64}$";
const SOURCE_URI: &str = r"^[a-zA-Z][a-zA-Z0-9+.-]*:\S+$";

const DIGEST: &str = "889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb";

fn graphic(value: &str) -> bool {
    value.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

fn graphic_or_space(value: &str) -> bool {
    value.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

fn oracle(pattern: &str, ascii: fn(&str) -> bool, value: &str) -> bool {
    ascii(value) && Regex::new(pattern).unwrap().is_match(value)
}

// ---------------------------------------------------------------- examples

#[test]
fn bldimg_accepts_the_examples_given_in_the_sep() {
    for value in [
        format!("docker.io/repo/image@sha256:{DIGEST}"),
        format!("registry.example.com:5000/repo/image@sha256:{DIGEST}"),
        format!("docker.io/stellar/stellar-cli:30.0.1@sha256:{DIGEST}"),
        format!("localhost/image@sha256:{DIGEST}"),
        format!("localhost:5000/image@sha256:{DIGEST}"),
    ] {
        assert!(sep58::is_bldimg(value.as_bytes()), "{value}");
    }
}

#[test]
fn bldimg_rejects_docker_hub_short_references() {
    // "implicit Docker-Hub-style short references like `repo/image@sha256:...`
    // are not conformant"
    let value = format!("stellar/stellar-cli@sha256:{DIGEST}");
    assert!(!sep58::is_bldimg(value.as_bytes()));
}

#[test]
fn bldimg_rejects_a_tag_without_a_digest() {
    assert!(!sep58::is_bldimg(b"docker.io/stellar/stellar-cli:30.0.1"));
}

#[test]
fn bldimg_rejects_a_digest_that_is_not_64_lowercase_hex() {
    let upper = format!("docker.io/a/b@sha256:{}", DIGEST.to_uppercase());
    let short = format!("docker.io/a/b@sha256:{}", &DIGEST[..63]);
    let long = format!("docker.io/a/b@sha256:{DIGEST}0");
    for value in [upper, short, long] {
        assert!(!sep58::is_bldimg(value.as_bytes()), "{value}");
    }
}

#[test]
fn bldimg_rejects_a_second_at_sign() {
    let value = format!("docker.io/a@b@sha256:{DIGEST}");
    assert!(!sep58::is_bldimg(value.as_bytes()));
}

#[test]
fn bldopt_accepts_the_examples_given_in_the_sep() {
    for value in [
        "--profile=release",
        "--features=foo,bar",
        "--no-default-features",
        "--locked",
        "--manifest-path=contracts/foo/Cargo.toml",
    ] {
        assert!(sep58::is_bldopt(value.as_bytes()), "{value}");
    }
}

#[test]
fn bldopt_rejects_anything_that_is_not_one_long_flag() {
    for value in [
        "",
        "-",
        "--",
        "-v",
        "--9lives",
        "--flag=",
        "--flag value",
        "build",
        "--a b=c",
    ] {
        assert!(!sep58::is_bldopt(value.as_bytes()), "{value:?}");
    }
}

#[test]
fn bldarg_accepts_any_non_empty_single_line() {
    for value in ["contract", "build", "--flag", "a b"] {
        assert!(sep58::is_bldarg(value.as_bytes()), "{value}");
    }
}

#[test]
fn bldarg_rejects_empty_and_multi_line_values() {
    for value in ["", "a\nb", "a\n"] {
        assert!(!sep58::is_bldarg(value.as_bytes()), "{value:?}");
    }
}

#[test]
fn source_uri_accepts_https_and_other_schemes() {
    for value in [
        "https://example.com/my-contract-v1.0.0.tar.gz",
        "ipfs://bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi",
        "git+ssh://host/repo",
    ] {
        assert!(sep58::is_source_uri(value.as_bytes()), "{value}");
    }
}

#[test]
fn source_uri_rejects_missing_scheme_or_whitespace() {
    for value in [
        "",
        "example.com/x.tar.gz",
        "https:",
        ":x",
        "1http://x",
        "https://a b",
    ] {
        assert!(!sep58::is_source_uri(value.as_bytes()), "{value:?}");
    }
}

#[test]
fn source_sha256_is_exactly_64_lowercase_hex_digits() {
    assert!(sep58::is_source_sha256(DIGEST.as_bytes()));
    assert!(!sep58::is_source_sha256(DIGEST.to_uppercase().as_bytes()));
    assert!(!sep58::is_source_sha256(&DIGEST.as_bytes()[..63]));
    assert!(!sep58::is_source_sha256(b""));
}

#[test]
fn non_ascii_bytes_are_rejected_everywhere() {
    let image = format!("docker.io/caf\u{e9}/image@sha256:{DIGEST}");
    assert!(!sep58::is_bldimg(image.as_bytes()));
    assert!(!sep58::is_bldopt("--features=caf\u{e9}".as_bytes()));
    assert!(!sep58::is_bldarg("caf\u{e9}".as_bytes()));
    assert!(!sep58::is_source_uri(
        "https://caf\u{e9}.example/x".as_bytes()
    ));
    assert!(!sep58::is_bldarg(&[0xff, 0xfe]));
}

// ------------------------------------------------- differential properties

/// Bytes that show up in real values, plus the ones the rules single out.
fn alphabet() -> impl Strategy<Value = char> {
    prop_oneof![
        8 => proptest::char::range('a', 'z'),
        2 => proptest::char::range('A', 'Z'),
        3 => proptest::char::range('0', '9'),
        6 => proptest::sample::select(vec!['-', '_', '=', '.', ':', '/', '@', '+', ',']),
        1 => proptest::sample::select(vec![' ', '\t', '\n', '\r', '\u{b}', '\u{c}', '\u{0}', '\u{7f}', '\u{e9}']),
    ]
}

fn noise() -> impl Strategy<Value = String> {
    proptest::collection::vec(alphabet(), 0..40).prop_map(|c| c.into_iter().collect())
}

/// A value that is valid by construction, so that edits land near the border.
fn well_formed(kind: usize) -> BoxedStrategy<String> {
    match kind {
        0 => (
            "[a-z]{1,8}(\\.[a-z]{2,4}|:[0-9]{2,4})",
            "[a-z0-9/:._-]{1,20}",
            "[0-9a-f]{64}",
        )
            .prop_map(|(host, path, digest)| format!("{host}/{path}@sha256:{digest}"))
            .boxed(),
        1 => (
            "[A-Za-z][A-Za-z0-9_-]{0,12}",
            proptest::option::of("[ -~]{1,16}"),
        )
            .prop_map(|(name, value)| match value {
                Some(value) => format!("--{name}={value}"),
                None => format!("--{name}"),
            })
            .boxed(),
        2 => "[ -~]{1,24}".boxed(),
        3 => ("[a-zA-Z][a-zA-Z0-9+.-]{0,8}", "[!-~]{1,24}")
            .prop_map(|(scheme, rest)| format!("{scheme}:{rest}"))
            .boxed(),
        _ => "[0-9a-f]{64}".boxed(),
    }
}

/// Replace, insert or delete one character of a well-formed value.
fn edited(kind: usize) -> impl Strategy<Value = String> {
    (
        well_formed(kind),
        any::<prop::sample::Index>(),
        alphabet(),
        0..3u8,
    )
        .prop_map(|(value, at, with, how)| {
            let mut chars: Vec<char> = value.chars().collect();
            let i = at.index(chars.len());
            match how {
                0 => chars[i] = with,
                1 => chars.insert(i, with),
                _ => {
                    chars.remove(i);
                }
            }
            chars.into_iter().collect()
        })
}

fn candidates(kind: usize) -> impl Strategy<Value = String> {
    prop_oneof![2 => well_formed(kind), 5 => edited(kind), 2 => noise()]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn bldimg_matches_the_sep_regex(value in candidates(0)) {
        prop_assert_eq!(sep58::is_bldimg(value.as_bytes()), oracle(BLDIMG, graphic, &value));
    }

    #[test]
    fn bldopt_matches_the_sep_regex(value in candidates(1)) {
        prop_assert_eq!(sep58::is_bldopt(value.as_bytes()), oracle(BLDOPT, graphic_or_space, &value));
    }

    #[test]
    fn bldarg_matches_the_sep_regex(value in candidates(2)) {
        prop_assert_eq!(sep58::is_bldarg(value.as_bytes()), oracle(BLDARG, graphic_or_space, &value));
    }

    #[test]
    fn source_uri_matches_the_sep_regex(value in candidates(3)) {
        prop_assert_eq!(sep58::is_source_uri(value.as_bytes()), oracle(SOURCE_URI, graphic, &value));
    }

    #[test]
    fn source_sha256_matches_the_sep_regex(value in candidates(4)) {
        prop_assert_eq!(sep58::is_source_sha256(value.as_bytes()), oracle(SOURCE_SHA256, graphic, &value));
    }

    #[test]
    fn arbitrary_bytes_never_panic(value in proptest::collection::vec(any::<u8>(), 0..200)) {
        let _ = sep58::is_bldimg(&value);
        let _ = sep58::is_bldopt(&value);
        let _ = sep58::is_bldarg(&value);
        let _ = sep58::is_source_uri(&value);
        let _ = sep58::is_source_sha256(&value);
    }
}
