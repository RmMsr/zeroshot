use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
use serde_json::{Value, json};

use super::*;
use crate::native_v2_candidate::test_support::{full_graph, success_node};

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
        "conditions": {
            "zeroshotVersion": "1.2.3",
            "target": "local",
            "size": "host",
            "graph": {
                "digest": "b".repeat(64),
                "spec": full_graph(vec![success_node()]),
            },
            "runtimePlan": {
                "digest": "c".repeat(64),
                "plan": {"harness": "codex", "provider": "openai", "size": "host", "nodes": {}},
            },
            "activeMemory": {"repository": true, "graph": false, "lessonsDigest": null},
            "nodes": {"worker": {
                "harness": "codex", "harnessVersion": null, "provider": "openai",
                "model": "gpt-5.6", "effort": null,
            }},
        },
        "fingerprint": "d".repeat(64),
        "host": {
            "id": null,
            "operatingSystem": {"name": "Linux", "version": null},
            "cpuModel": null,
            "cores": null,
            "memoryBytes": null,
        },
        "outcome": {"status": "succeeded"},
        "wallTimeMs": 1078,
        "tokenUsage": null,
        "retries": null,
        "runId": "01a2af6c-1956-7d03-9e83-2ed49698a8c6",
        "branch": null,
        "headCommit": null,
    })
}

#[test]
fn unknown_values_are_stored_as_null() {
    let sample: Sample = serde_json::from_value(document()).assert_value();
    assert_eq!(serde_json::to_value(&sample).assert_value(), document());
}

#[test]
fn unknown_fields_are_rejected_at_every_level() {
    for place in [
        "",
        "/scenario",
        "/outcome",
        "/conditions",
        "/conditions/graph",
        "/conditions/graph/spec",
        "/conditions/runtimePlan",
        "/conditions/runtimePlan/plan",
        "/conditions/activeMemory",
        "/conditions/nodes/worker",
        "/host",
        "/host/operatingSystem",
    ] {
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
fn a_sample_without_its_starting_conditions_is_rejected() {
    for field in ["conditions", "fingerprint", "host"] {
        let mut sample = document();
        sample.as_object_mut().assert_value().remove(field);
        let error = serde_json::from_value::<Sample>(sample)
            .assert_error()
            .to_string();
        assert!(error.contains(field), "{error}");
    }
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
