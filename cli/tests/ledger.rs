//! Reading what the Stellar CLI prints about the ledger: a guarded contract's
//! stored policy, and the registry's events.

use countersign::events::{self, Request};
use countersign::policy::{self, Policy};
use countersign::watching;

const REGISTRY: &str = "CC33Z6BWSGULYFHJX6OCVUDZG2BSZ6RCRU4PZVHQWFW6RFARRLRPD2XD";
const A: &str = "GCCRGTNGWF677PRELPVSG4FAPYJ6ASFSJWKPEDZKAXGPCOJYUI4SWUXI";
const B: &str = "GBPDY3HSLAIBYZPMDM4MEN4FAQFCHGE4YAJ3G2W6SDCC4VUI3NAUISKJ";
const WASM: &str = "6e1f9f90a5e47bf7f9c9065cb20cad743079e345dd37f17c3d363844c6487f04";

fn policy_value(
    threshold: u32,
    verifiers: &[&str],
    notice: serde_json::Value,
) -> serde_json::Value {
    let verifiers: Vec<_> = verifiers
        .iter()
        .map(|address| serde_json::json!({ "address": address }))
        .collect();
    serde_json::json!({"map": [
        {"key": {"symbol": "notice"}, "val": notice},
        {"key": {"symbol": "registry"}, "val": {"address": REGISTRY}},
        {"key": {"symbol": "threshold"}, "val": {"u32": threshold}},
        {"key": {"symbol": "verifiers"}, "val": {"vec": verifiers}},
    ]})
}

/// The shape `stellar ledger entry fetch contract-data --instance` prints.
fn entry(executable: serde_json::Value, storage: serde_json::Value) -> String {
    serde_json::json!({"entries": [{
        "key": {"contract_data": {"key": "ledger_key_contract_instance"}},
        "val": {"contract_data": {"ext": "v0", "val": {"contract_instance": {
            "executable": executable, "storage": storage}}}},
        "liveUntilLedgerSeq": 9405216}], "latestLedger": 6379677})
    .to_string()
}

#[test]
fn a_guarded_contracts_policy_is_read_from_its_own_storage() {
    let stored = serde_json::json!([
        {"key": {"symbol": "cs_policy"}, "val": policy_value(2, &[A, B], serde_json::json!({"u64": 86400}))},
        {"key": {"vec": [{"symbol": "Admin"}]}, "val": {"address": A}},
    ]);

    let contract = policy::read(&entry(serde_json::json!({ "wasm": WASM }), stored)).unwrap();

    assert_eq!(contract.wasm_hash.as_deref(), Some(WASM));
    assert_eq!(
        contract.policy,
        Some(Policy {
            notice: Some(86400),
            registry: REGISTRY.to_string(),
            threshold: 2,
            verifiers: vec![A.to_string(), B.to_string()],
        })
    );
    assert_eq!(contract.pending, None);
}

/// Contracts deployed with the first version of the guard stored no notice.
/// The contract reads that as `None`, and so does the tool.
#[test]
fn a_policy_stored_without_a_notice_period_is_a_fixed_one() {
    for storage in [
        serde_json::json!([{"key": {"symbol": "cs_policy"}, "val": policy_value(1, &[A], serde_json::json!("void"))}]),
        serde_json::json!([{"key": {"symbol": "cs_policy"}, "val": {"map": [
            {"key": {"symbol": "registry"}, "val": {"address": REGISTRY}},
            {"key": {"symbol": "threshold"}, "val": {"u32": 1}},
            {"key": {"symbol": "verifiers"}, "val": {"vec": [{"address": A}]}}]}}]),
    ] {
        let contract = policy::read(&entry(serde_json::json!({ "wasm": WASM }), storage)).unwrap();
        assert_eq!(contract.policy.unwrap().notice, None);
    }
}

#[test]
fn an_announced_policy_is_read_with_the_time_it_takes_effect() {
    let storage = serde_json::json!([
        {"key": {"symbol": "cs_next"}, "val": {"map": [
            {"key": {"symbol": "effective_at"}, "val": {"u64": "1797922042"}},
            {"key": {"symbol": "policy"}, "val": policy_value(1, &[B], serde_json::json!({"u64": 60}))}]}},
        {"key": {"symbol": "cs_policy"}, "val": policy_value(1, &[A], serde_json::json!({"u64": 60}))},
    ]);

    let contract = policy::read(&entry(serde_json::json!({ "wasm": WASM }), storage)).unwrap();

    let (effective_at, next) = contract.pending.unwrap();
    assert_eq!(effective_at, 1_797_922_042);
    assert_eq!(next.verifiers, [B]);
}

#[test]
fn a_contract_that_does_not_use_the_guard_has_no_policy() {
    for storage in [serde_json::json!([]), serde_json::Value::Null] {
        let contract = policy::read(&entry(serde_json::json!({ "wasm": WASM }), storage)).unwrap();
        assert_eq!(contract.policy, None);
    }
}

/// Such a contract gets new code without being called, so no guard runs.
#[test]
fn a_contract_run_by_reference_or_built_in_has_no_wasm_of_its_own() {
    for executable in [
        serde_json::json!("stellar_asset"),
        serde_json::json!({"external_ref": {"contract": REGISTRY}}),
    ] {
        let contract = policy::read(&entry(executable, serde_json::json!([]))).unwrap();
        assert_eq!(contract.wasm_hash, None);
    }
}

#[test]
fn an_answer_without_the_contract_is_an_error() {
    assert!(policy::read(r#"{"entries":[],"latestLedger":1}"#).is_err());
    assert!(policy::read("not json").is_err());
}

#[test]
fn a_policy_that_cannot_be_read_is_an_error_and_not_no_policy() {
    let storage = serde_json::json!([{"key": {"symbol": "cs_policy"}, "val": {"u32": 1}}]);
    assert!(policy::read(&entry(serde_json::json!({ "wasm": WASM }), storage)).is_err());
}

// ----------------------------------------------------------------- events

fn requested(ledger: u32, author: &str, byte: &str) -> String {
    serde_json::json!({"id": format!("{ledger}-0"), "ledger": ledger, "type": "contract", "contract_id": REGISTRY,
        "event_name": "Requested", "prefix_topics": ["requested"],
        "params": {"wasm_hash": byte.repeat(32), "author": author, "recipe_id": "11".repeat(32)}})
    .to_string()
}

#[test]
fn requests_are_picked_out_of_the_registrys_events() {
    let attested = format!(
        r#"{{"ledger":7,"contract_id":"{REGISTRY}","event_name":"Attested","params":{{"wasm_hash":"{WASM}"}}}}"#
    );
    let printed = [requested(5, A, "aa"), attested, requested(9, B, "bb")].join("\n");

    assert_eq!(
        events::requests(&printed),
        [
            Request {
                author: A.to_string(),
                wasm_hash: "aa".repeat(32),
                recipe_id: "11".repeat(32)
            },
            Request {
                author: B.to_string(),
                wasm_hash: "bb".repeat(32),
                recipe_id: "11".repeat(32)
            },
        ]
    );
}

/// Anyone can publish through the registry, and the values end up as
/// arguments to other commands. Nothing but well-formed ones gets that far.
#[test]
fn an_event_with_values_of_the_wrong_shape_is_skipped() {
    let odd = requested(5, "--network=evil", "aa");
    let short = requested(5, A, "a");
    assert_eq!(
        events::requests(&format!("{odd}\n{short}\nNo events\n")),
        []
    );
}

/// The RPC server looks at 10,000 ledgers per question and says "No events"
/// when there are none among them, even if there are some after.
#[test]
fn a_long_stretch_of_ledgers_is_asked_about_in_parts() {
    assert_eq!(events::windows(100, 200), [100]);
    assert_eq!(events::windows(0, 20_000), [0, 9_000, 18_000]);
    assert_eq!(events::windows(200, 100), Vec::<u32>::new());
}

/// Leaving the author to the server is what keeps a stranger's thousand
/// requests from pushing a followed author's off the page.
#[test]
fn requests_can_be_asked_for_by_author() {
    assert_eq!(
        events::request_topics(None).unwrap(),
        "AAAADwAAAAlyZXF1ZXN0ZWQAAAA=,*,*"
    );
    let filter = events::request_topics(Some(A)).unwrap();
    let author = filter
        .strip_prefix("AAAADwAAAAlyZXF1ZXN0ZWQAAAA=,*,")
        .unwrap();
    use stellar_xdr::{Limits, ReadXdr, ScVal};
    let ScVal::Address(address) = ScVal::from_xdr_base64(author, Limits::none()).unwrap() else {
        panic!("not an address");
    };
    assert_eq!(address.to_string(), A);
    assert!(events::request_topics(Some("G,*")).is_err());
}

#[test]
fn a_full_page_of_events_is_followed_by_the_next() {
    let printed = [requested(5, A, "aa"), requested(9, B, "bb")].join("\n");
    assert_eq!(events::next_page(&printed, 2).as_deref(), Some("9-0"));
    assert_eq!(events::next_page(&printed, 3), None);
    assert_eq!(events::next_page("No events", 1), None);
}

/// A contract that never calls the guard can store what it likes under the
/// guard's name. "0 of 3 verifiers" must not come out as verified.
#[test]
fn a_policy_the_guard_would_never_accept_is_an_error() {
    let read = |value: serde_json::Value| {
        let storage = serde_json::json!([{"key": {"symbol": "cs_policy"}, "val": value}]);
        policy::read(&entry(serde_json::json!({ "wasm": WASM }), storage))
    };
    let void = serde_json::json!("void");
    assert_eq!(
        policy::MAX_VERIFIERS,
        countersign_interface::MAX_VERIFIERS as usize
    );
    let many: Vec<&str> = vec![A; 17];
    assert!(read(policy_value(2, &[A, B], void.clone())).is_ok());
    for (threshold, verifiers) in [
        (0, &[A, B][..]),
        (3, &[A, B][..]),
        (0, &[][..]),
        (2, &[A, A][..]),
        (1, &many[..]),
    ] {
        let read = read(policy_value(threshold, verifiers, void.clone()));
        assert!(read.is_err(), "{threshold} of {verifiers:?}");
    }
    assert!(read(serde_json::json!({"u32": 1})).is_err());
}

/// The same verifiers at another registry are worth nothing: that registry
/// can say whatever its author likes in their name.
#[test]
fn an_announced_change_of_registry_or_notice_is_said_out_loud() {
    let now = Policy {
        notice: Some(604_800),
        registry: REGISTRY.to_string(),
        threshold: 1,
        verifiers: vec![A.to_string()],
    };
    let next = Policy {
        notice: Some(1),
        registry: "CSOMEOTHER".to_string(),
        ..now.clone()
    };

    let changes = now.changes(&next);

    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(changes[0].contains("ANOTHER REGISTRY, CSOMEOTHER"));
    assert!(changes[1].contains("1 seconds"));
    assert_eq!(now.changes(&now).len(), 1);
    let fixed = Policy {
        notice: None,
        ..now.clone()
    };
    assert!(now.changes(&fixed)[0].contains("never be changed"));
}

/// A verifier needs only the code of a contract it watches. An odd policy
/// must not keep it from checking.
#[test]
fn the_code_is_known_even_if_the_policy_cannot_be_read() {
    let storage = serde_json::json!([{"key": {"symbol": "cs_policy"}, "val": {"u32": 1}}]);
    let printed = entry(serde_json::json!({ "wasm": WASM }), storage);
    assert_eq!(policy::wasm_hash(&printed).unwrap().as_deref(), Some(WASM));
}

// ------------------------------------------------- what a watcher acts on

const RECIPE: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const OTHER: &str = "2222222222222222222222222222222222222222222222222222222222222222";

fn said(recipe_id: &str, outcome: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"ledger": 7, "outcome": outcome, "recipe_id": recipe_id})
}

#[test]
fn code_without_a_statement_is_work_and_code_with_one_is_not() {
    let mismatch = said(RECIPE, serde_json::json!({ "Mismatch": OTHER }));

    assert!(watching::is_work(&serde_json::Value::Null, None));
    assert!(watching::is_work(&serde_json::Value::Null, Some(RECIPE)));
    assert!(!watching::is_work(&mismatch, None));
    assert!(!watching::is_work(&mismatch, Some(RECIPE)));
    // The author came back with another recipe. That one may be right.
    assert!(watching::is_work(&mismatch, Some(OTHER)));
}

/// Otherwise anyone could have a verifier take back a confirmation, by asking
/// about the same code with a recipe that does not lead to it.
#[test]
fn a_request_cannot_put_a_confirmation_back_in_question() {
    let reproduced = said(RECIPE, serde_json::json!("Reproduced"));
    assert!(!watching::is_work(&reproduced, Some(OTHER)));
}

/// An objection blocks an upgrade. It is only fair against what the code says
/// about itself, not against a recipe a stranger made up for it.
#[test]
fn a_mismatch_with_a_recipe_the_code_does_not_claim_is_not_an_objection() {
    assert!(watching::is_fair(false, RECIPE, Some(RECIPE)));
    assert!(!watching::is_fair(false, RECIPE, Some(OTHER)));
    assert!(!watching::is_fair(false, RECIPE, None));

    for claimed in [Some(RECIPE), Some(OTHER), None] {
        assert!(watching::is_fair(true, RECIPE, claimed));
    }
}

#[test]
fn a_check_that_could_not_be_made_is_tried_again_less_and_less_often() {
    assert_eq!(
        [1, 2, 3, 4].map(|failures| watching::wait_after(failures, 60)),
        [60, 120, 240, 480]
    );
    assert_eq!(watching::wait_after(200, 60), 6 * 60 * 60);
    assert_eq!(watching::wait_after(1, 0), 1);
}
