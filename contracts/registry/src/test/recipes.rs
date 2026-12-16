use countersign_interface::{Error, Recipe, MAX_BLDARG, MAX_BLDOPT, MAX_URI_LEN, MAX_VALUE_LEN};
use sha2::{Digest, Sha256};
use soroban_sdk::xdr::{
    Limits, ScBytes, ScMap, ScMapEntry, ScString, ScSymbol, ScVal, ScVec, WriteXdr,
};
use soroban_sdk::{vec, BytesN, Env, String, Vec};
use std::string::String as StdString;
use std::vec::Vec as StdVec;

use super::{hash, recipe, text, Fixture, IMAGE, URI};

fn rejected(change: impl FnOnce(&Env, &mut Recipe)) -> Error {
    let f = Fixture::new();
    let mut r = recipe(&f.env, 1);
    change(&f.env, &mut r);
    f.client()
        .try_propose(&r)
        .expect_err("the recipe should have been rejected")
        .expect("the rejection should be a registry error")
}

fn long(env: &Env, prefix: &str, total: u32) -> String {
    let mut value = StdString::from(prefix);
    while (value.len() as u32) < total {
        value.push('a');
    }
    text(env, &value)
}

fn many(env: &Env, count: u32, entry: impl Fn(u32) -> StdString) -> Vec<String> {
    let mut entries = vec![env];
    for i in 0..count {
        entries.push_back(text(env, &entry(i)));
    }
    entries
}

// ---------------------------------------------------------------- storing

#[test]
fn a_proposed_recipe_can_be_read_back_by_its_id() {
    let f = Fixture::new();
    let r = recipe(&f.env, 1);

    let id = f.client().propose(&r);

    assert_eq!(f.client().recipe(&id), Some(r));
}

#[test]
fn an_id_that_was_never_proposed_has_no_recipe() {
    let f = Fixture::new();
    assert_eq!(f.client().recipe(&hash(&f.env, 9)), None);
}

#[test]
fn proposing_the_same_recipe_twice_returns_the_same_id() {
    let f = Fixture::new();
    let r = recipe(&f.env, 1);

    let first = f.client().propose(&r);
    let second = f.client().propose(&r);

    assert_eq!(first, second);
}

#[test]
fn different_sources_have_different_ids() {
    let f = Fixture::new();
    let one = f.client().propose(&recipe(&f.env, 1));
    let two = f.client().propose(&recipe(&f.env, 2));
    assert_ne!(one, two);
}

#[test]
fn recipe_id_does_not_store_anything() {
    let f = Fixture::new();
    let id = f.client().recipe_id(&recipe(&f.env, 1));
    assert_eq!(f.client().recipe(&id), None);
}

#[test]
fn proposing_needs_no_authorization() {
    let f = Fixture::new();
    f.client().propose(&recipe(&f.env, 1));
    assert_eq!(f.env.auths(), std::vec![]);
}

/// The id is the SHA-256 of the recipe's XDR encoding: a map with the five
/// SEP-58 field names as symbol keys, in ascending order. This test builds
/// that encoding by hand so that tools outside the contract can rely on it.
#[test]
fn the_id_is_the_sha256_of_the_recipe_as_an_xdr_map() {
    fn symbol(name: &str) -> ScVal {
        ScVal::Symbol(ScSymbol(name.try_into().unwrap()))
    }
    fn string(value: &str) -> ScVal {
        ScVal::String(ScString(value.try_into().unwrap()))
    }
    fn list(values: StdVec<ScVal>) -> ScVal {
        ScVal::Vec(Some(ScVec(values.try_into().unwrap())))
    }
    fn entry(key: &str, val: ScVal) -> ScMapEntry {
        ScMapEntry {
            key: symbol(key),
            val,
        }
    }

    let f = Fixture::new();
    let encoded = ScVal::Map(Some(ScMap(
        std::vec![
            entry("bldarg", list(std::vec![])),
            entry("bldimg", string(IMAGE)),
            entry(
                "bldopt",
                list(std::vec![string("--locked"), string("--package=vault")])
            ),
            entry(
                "source_sha256",
                ScVal::Bytes(ScBytes([1u8; 32].try_into().unwrap()))
            ),
            entry("source_uri", string(URI)),
        ]
        .try_into()
        .unwrap(),
    )))
    .to_xdr(Limits::none())
    .unwrap();
    let expected: [u8; 32] = Sha256::digest(&encoded).into();

    let id = f.client().recipe_id(&recipe(&f.env, 1));

    assert_eq!(id, BytesN::from_array(&f.env, &expected));
}

#[test]
fn a_recipe_without_a_source_uri_is_accepted() {
    let f = Fixture::new();
    let mut r = recipe(&f.env, 1);
    r.source_uri = None;

    let id = f.client().propose(&r);

    assert_eq!(f.client().recipe(&id), Some(r));
}

#[test]
fn a_recipe_with_no_build_options_is_accepted() {
    let f = Fixture::new();
    let mut r = recipe(&f.env, 1);
    r.bldopt = vec![&f.env];
    f.client().propose(&r);
}

#[test]
fn a_recipe_with_its_own_build_arguments_is_accepted() {
    let f = Fixture::new();
    let mut r = recipe(&f.env, 1);
    r.bldarg = vec![
        &f.env,
        text(&f.env, "contract"),
        text(&f.env, "build"),
        text(&f.env, "extra"),
    ];
    f.client().propose(&r);
}

// -------------------------------------------------------------- rejecting

#[test]
fn an_image_without_a_registry_host_is_rejected() {
    let error = rejected(|env, r| {
        r.bldimg = text(
            env,
            "stellar/stellar-cli@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb",
        )
    });
    assert_eq!(error, Error::BadImage);
}

#[test]
fn an_image_pinned_only_by_tag_is_rejected() {
    let error = rejected(|env, r| r.bldimg = text(env, "docker.io/stellar/stellar-cli:30.0.1"));
    assert_eq!(error, Error::BadImage);
}

#[test]
fn a_build_option_that_is_not_a_long_flag_is_rejected() {
    let error = rejected(|env, r| r.bldopt = vec![env, text(env, "-v")]);
    assert_eq!(error, Error::BadBuildOption);
}

#[test]
fn an_empty_build_argument_is_rejected() {
    let error = rejected(|env, r| r.bldarg = vec![env, text(env, "")]);
    assert_eq!(error, Error::BadBuildArgument);
}

#[test]
fn a_source_uri_without_a_scheme_is_rejected() {
    let error = rejected(|env, r| r.source_uri = Some(text(env, "example.com/src.tar.gz")));
    assert_eq!(error, Error::BadSourceUri);
}

#[test]
fn build_options_out_of_order_are_rejected() {
    let error = rejected(|env, r| {
        r.bldopt = vec![env, text(env, "--package=vault"), text(env, "--locked")]
    });
    assert_eq!(error, Error::OptionsNotSorted);
}

#[test]
fn a_repeated_build_option_is_rejected() {
    let error =
        rejected(|env, r| r.bldopt = vec![env, text(env, "--locked"), text(env, "--locked")]);
    assert_eq!(error, Error::OptionsNotSorted);
}

#[test]
fn a_build_option_that_only_extends_the_previous_one_sorts_after_it() {
    let f = Fixture::new();
    let mut r = recipe(&f.env, 1);
    r.bldopt = vec![
        &f.env,
        text(&f.env, "--a"),
        text(&f.env, "--a-b"),
        text(&f.env, "--a=b"),
    ];
    f.client().propose(&r);
}

#[test]
fn the_default_build_arguments_must_be_left_out() {
    let error = rejected(|env, r| r.bldarg = vec![env, text(env, "contract"), text(env, "build")]);
    assert_eq!(error, Error::DefaultArgumentsSpelledOut);
}

#[test]
fn values_at_the_length_limit_are_accepted() {
    let f = Fixture::new();
    let mut r = recipe(&f.env, 1);
    r.bldarg = vec![&f.env, long(&f.env, "x", MAX_VALUE_LEN)];
    r.bldopt = vec![&f.env, long(&f.env, "--features=", MAX_VALUE_LEN)];
    r.source_uri = Some(long(&f.env, "https://", MAX_URI_LEN));
    f.client().propose(&r);
}

#[test]
fn an_image_longer_than_the_limit_is_rejected() {
    let error = rejected(|env, r| {
        let digest = &IMAGE[IMAGE.len() - 72..];
        let mut value = StdString::from("docker.io/");
        while value.len() + digest.len() <= MAX_VALUE_LEN as usize {
            value.push('a');
        }
        value.push_str(digest);
        r.bldimg = text(env, &value)
    });
    assert_eq!(error, Error::ValueTooLong);
}

#[test]
fn a_build_argument_longer_than_the_limit_is_rejected() {
    let error = rejected(|env, r| r.bldarg = vec![env, long(env, "x", MAX_VALUE_LEN + 1)]);
    assert_eq!(error, Error::ValueTooLong);
}

#[test]
fn a_build_option_longer_than_the_limit_is_rejected() {
    let error =
        rejected(|env, r| r.bldopt = vec![env, long(env, "--features=", MAX_VALUE_LEN + 1)]);
    assert_eq!(error, Error::ValueTooLong);
}

#[test]
fn a_source_uri_longer_than_the_limit_is_rejected() {
    let error = rejected(|env, r| r.source_uri = Some(long(env, "https://", MAX_URI_LEN + 1)));
    assert_eq!(error, Error::ValueTooLong);
}

#[test]
fn the_most_build_arguments_allowed_are_accepted_and_one_more_is_not() {
    let f = Fixture::new();
    let mut r = recipe(&f.env, 1);
    r.bldarg = many(&f.env, MAX_BLDARG, |i| std::format!("arg{i}"));
    f.client().propose(&r);

    let error = rejected(|env, r| r.bldarg = many(env, MAX_BLDARG + 1, |i| std::format!("arg{i}")));
    assert_eq!(error, Error::TooManyEntries);
}

#[test]
fn the_most_build_options_allowed_are_accepted_and_one_more_is_not() {
    let f = Fixture::new();
    let mut r = recipe(&f.env, 1);
    r.bldopt = many(&f.env, MAX_BLDOPT, |i| std::format!("--opt{i:02}"));
    f.client().propose(&r);

    let error =
        rejected(|env, r| r.bldopt = many(env, MAX_BLDOPT + 1, |i| std::format!("--opt{i:02}")));
    assert_eq!(error, Error::TooManyEntries);
}

#[test]
fn recipe_id_rejects_what_propose_rejects() {
    let f = Fixture::new();
    let mut r = recipe(&f.env, 1);
    r.bldimg = text(&f.env, "docker.io/stellar/stellar-cli:30.0.1");

    let error = f.client().try_recipe_id(&r).unwrap_err().unwrap();

    assert_eq!(error, Error::BadImage);
}

/// `fixtures/recipe_ids.json` is also read by the command-line tool's tests,
/// which compute the id without a contract. Both have to agree with it, so
/// they have to agree with each other.
#[test]
fn the_ids_in_the_shared_vectors_are_the_ids_this_contract_computes() {
    let f = Fixture::new();
    let file: serde_json::Value =
        serde_json::from_str(include_str!("../../../../fixtures/recipe_ids.json")).unwrap();
    let vectors = file["vectors"].as_array().unwrap();
    assert!(vectors.len() >= 3);

    for vector in vectors {
        let json = &vector["recipe"];
        let texts = |field: &str| {
            let mut out = Vec::new(&f.env);
            for item in json[field].as_array().unwrap() {
                out.push_back(text(&f.env, item.as_str().unwrap()));
            }
            out
        };
        let mut source = [0u8; 32];
        hex::decode_to_slice(json["source_sha256"].as_str().unwrap(), &mut source).unwrap();
        let recipe = Recipe {
            bldarg: texts("bldarg"),
            bldimg: text(&f.env, json["bldimg"].as_str().unwrap()),
            bldopt: texts("bldopt"),
            source_sha256: BytesN::from_array(&f.env, &source),
            source_uri: json["source_uri"].as_str().map(|uri| text(&f.env, uri)),
        };

        let id = f.client().recipe_id(&recipe);

        assert_eq!(
            hex::encode(id.to_array()),
            vector["id"].as_str().unwrap(),
            "{json}"
        );
    }
}
