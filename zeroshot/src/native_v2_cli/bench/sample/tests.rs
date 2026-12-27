use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
use serde_json::{Value, json};

use super::*;

fn document() -> Value {
    json!({
        "schema": SCHEMA,
        "id": "01a2af6c-1dae-7c02-8e10-d83cbcd72ebc",
        "scenario": {
            "name": "fix",
            "digest": "a".repeat(64),
            "startCommit": "8d1f0c7be2a94356f1d20c9b7a4e6835d0c1f2ab",
        },
        "startedAt": 1_798_239_426_902_u64,
        "role": "baseline",
        "tags": {},
        "conditions": {"delivery": "pull_request"},
        "fingerprint": "d".repeat(64),
        "outcome": {"status": "succeeded"},
        "wallTimeMs": 1078,
        "tokenUsage": null,
        "retries": null,
        "runId": "01a2af6c-1956-7d03-9e83-2ed49698a8c6",
        "branch": null,
        "headCommit": null,
        "delivery": {"remoteBranch": null, "pullRequest": null, "timeMs": 0},
    })
}

#[test]
fn unknown_values_are_stored_as_null() {
    let sample: Sample = serde_json::from_value(document()).assert_value();
    assert_eq!(serde_json::to_value(&sample).assert_value(), document());
}

#[test]
fn unknown_fields_are_rejected_at_every_level() {
    for place in ["", "/scenario", "/outcome", "/conditions", "/delivery"] {
        let mut sample = document();
        let object = sample.pointer_mut(place).assert_value();
        object["surprise"] = json!(1);
        let error = serde_json::from_value::<Sample>(sample)
            .assert_error()
            .to_string();
        assert!(error.contains("surprise"), "{place}: {error}");
    }
}

#[test]
fn a_sample_without_its_conditions_or_delivery_is_rejected() {
    for field in ["conditions", "fingerprint", "delivery"] {
        let mut sample = document();
        sample.as_object_mut().assert_value().remove(field);
        let error = serde_json::from_value::<Sample>(sample)
            .assert_error()
            .to_string();
        assert!(error.contains(field), "{error}");
    }
}

#[test]
fn what_was_delivered_does_not_change_the_fingerprint() {
    let requested: Sample = serde_json::from_value(document()).assert_value();
    let mut delivered = document();
    delivered["delivery"] = json!({
        "remoteBranch": "zeroshot-bench/fix/1",
        "pullRequest": "https://forge.example/acme/widgets/pull/7",
        "timeMs": 4200,
    });
    let delivered: Sample = serde_json::from_value(delivered).assert_value();
    assert_ne!(delivered.delivery, requested.delivery);
    assert_eq!(
        delivered.conditions.fingerprint().assert_value(),
        requested.conditions.fingerprint().assert_value()
    );
}

#[test]
fn a_record_replaces_nothing_and_leaves_no_temporary_file() {
    let state = openengine_cluster_testkit::TemporaryDirectory::for_test("bench-sample");
    let sample: Sample = serde_json::from_value(document()).assert_value();
    let folder = SampleFolder::create(state.as_path(), "fix", &sample.id).assert_value();
    folder.store(&sample).assert_value();
    let files: Vec<_> = std::fs::read_dir(folder.path())
        .assert_value()
        .map(|entry| entry.assert_value().file_name())
        .collect();
    assert_eq!(files, [RECORD]);
    let stored = std::fs::read(folder.path().join(RECORD)).assert_value();
    let stored: Value = serde_json::from_slice(&stored).assert_value();
    assert_eq!(stored, document());
}
