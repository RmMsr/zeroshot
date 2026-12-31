use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
use serde_json::json;

use super::*;
use crate::native_v2_candidate::test_support::{full_graph, success_node};

/// The stored conditions of a review without unknown values.
fn review() -> Value {
    json!({
        "zeroshotVersion": "1.2.3",
        "target": "local",
        "delivery": "local",
        "size": "host",
        "graph": {"digest": "a".repeat(64), "spec": full_graph(vec![success_node()])},
        "runtimePlan": {
            "digest": "b".repeat(64),
            "plan": {"harness": "codex", "provider": "openai", "size": "host", "nodes": {}},
        },
        "activeMemory": {"repository": true, "graph": false, "lessonsDigest": "c".repeat(64)},
        "nodes": {"review": {
            "harness": "codex", "harnessVersion": "0.155.0", "provider": "openai",
            "model": "gpt-6.1-sol", "resolvedModels": ["gpt-6.1-sol-1"], "effort": "low",
        }},
    })
}

fn check() -> Value {
    json!({"zeroshotVersion": "1.2.3", "target": "local", "command": ["npm", "test"]})
}

fn grading(conditions: Value, result: Value) -> Value {
    let kind = if conditions.get("command").is_some() {
        "check"
    } else {
        "review"
    };
    json!({
        "id": "01a2af6c-1dae-7c02-8e10-d83cbcd72ebc",
        "startedAt": 1_798_239_426_902_u64,
        "kind": kind,
        "conditions": conditions,
        "fingerprint": "d".repeat(64),
        "host": {
            "id": null,
            "operatingSystem": {"name": "Linux", "version": null},
            "cpuModel": null,
            "cores": null,
            "memoryBytes": null,
        },
        "wallTimeMs": 12,
        "tokenUsage": null,
        "result": result,
    })
}

fn differences(recorded: Value, used: Value) -> Value {
    let recorded: GradingConditions = serde_json::from_value(recorded).assert_value();
    let used: GradingConditions = serde_json::from_value(used).assert_value();
    json!(recorded.differences(&used).assert_value())
}

#[test]
fn every_kind_of_grading_reads_back_as_it_was_stored() {
    let mut priced = grading(
        review(),
        json!({"status": "reviewed", "high": 1, "medium": 0, "low": 2}),
    );
    priced["cost"] = json!({"usd": 0.0123, "complete": true});
    priced["runId"] = json!("01a2af6c-1956-7d03-9e83-2ed49698a8c6");
    for stored in [
        priced,
        grading(review(), json!({"status": "not_graded", "reason": "x"})),
        grading(check(), json!({"status": "passed", "exitCode": 0})),
        grading(check(), json!({"status": "failed", "exitCode": 3})),
        grading(check(), json!({"status": "failed", "exitCode": null})),
    ] {
        let grading: Grading = serde_json::from_value(stored.clone()).assert_value();
        assert_eq!(serde_json::to_value(&grading).assert_value(), stored);
        assert_eq!(grading.conditions.kind(), grading.kind);
    }
}

#[test]
fn unknown_fields_of_a_grading_are_rejected() {
    let passed = json!({"status": "passed", "exitCode": 0});
    for conditions in [check(), review()] {
        for place in ["", "/conditions", "/host", "/result"] {
            let mut stored = grading(conditions.clone(), passed.clone());
            stored.pointer_mut(place).assert_value()["surprise"] = json!(1);
            let error = serde_json::from_value::<Grading>(stored).assert_error();
            assert!(error.to_string().contains("surprise"), "{place}: {error}");
        }
    }
}

#[test]
fn equal_configurations_have_no_differences() {
    assert_eq!(differences(review(), review()), json!([]));
    assert_eq!(differences(check(), check()), json!([]));
}

#[test]
fn every_part_that_differs_is_named_with_both_values() {
    let mut used = review();
    used["zeroshotVersion"] = json!("1.3.0");
    used["graph"]["digest"] = json!("e".repeat(64));
    used["runtimePlan"]["digest"] = json!("f".repeat(64));
    used["activeMemory"]["lessonsDigest"] = json!("0".repeat(64));
    used["nodes"]["review"]["harnessVersion"] = json!("0.156.0");
    used["nodes"]["review"]["effort"] = json!("high");
    used["nodes"]["review"]["resolvedModels"] = json!(["gpt-6.1-sol-1", "gpt-6.1-sol-2"]);
    let part = |part: &str, recorded: Value, used: Value| json!({"part": part, "recorded": recorded, "used": used});
    assert_eq!(
        differences(review(), used),
        json!([
            part(
                "activeMemory.lessonsDigest",
                json!("c".repeat(64)),
                json!("0".repeat(64))
            ),
            part("graph", json!("a".repeat(64)), json!("e".repeat(64))),
            part("nodes.review.effort", json!("low"), json!("high")),
            part(
                "nodes.review.harnessVersion",
                json!("0.155.0"),
                json!("0.156.0")
            ),
            part(
                "nodes.review.resolvedModels",
                json!(["gpt-6.1-sol-1"]),
                json!(["gpt-6.1-sol-1", "gpt-6.1-sol-2"])
            ),
            part("runtimePlan", json!("b".repeat(64)), json!("f".repeat(64))),
            part("zeroshotVersion", json!("1.2.3"), json!("1.3.0")),
        ])
    );
    let mut used = check();
    used["zeroshotVersion"] = json!("1.3.0");
    assert_eq!(
        differences(check(), used),
        json!([part("zeroshotVersion", json!("1.2.3"), json!("1.3.0"))])
    );
}

#[test]
fn a_value_that_is_unknown_on_any_side_cannot_be_confirmed_as_equal() {
    for (pointer, part) in [
        ("/activeMemory/lessonsDigest", "activeMemory.lessonsDigest"),
        (
            "/nodes/review/harnessVersion",
            "nodes.review.harnessVersion",
        ),
        (
            "/nodes/review/resolvedModels",
            "nodes.review.resolvedModels",
        ),
    ] {
        let known = review();
        let value = known.pointer(pointer).assert_value().clone();
        let mut unknown = review();
        *unknown.pointer_mut(pointer).assert_value() = Value::Null;
        for (recorded, used, values) in [
            (&unknown, &known, [Value::Null, value.clone()]),
            (&known, &unknown, [value, Value::Null]),
            (&unknown, &unknown, [Value::Null, Value::Null]),
        ] {
            assert_eq!(
                differences(recorded.clone(), used.clone()),
                json!([{"part": part, "recorded": values[0], "used": values[1]}])
            );
        }
    }
}

#[test]
fn an_effort_that_is_not_set_is_compared_like_that_of_two_samples() {
    let default = json!({"state": "harness_default"});
    let disabled = json!({"state": "reasoning_not_enabled"});
    let reviewed = |changes: Value| {
        let mut review = review();
        for (field, value) in changes.as_object().assert_value() {
            review["nodes"]["review"][field] = value.clone();
        }
        review
    };
    let gateway = |mut changes: Value| {
        changes["harness"] = json!("pi");
        changes["provider"] = json!("gateway");
        reviewed(changes)
    };
    let unset = || reviewed(json!({"effort": null}));
    // Both values of the effort, if it is listed.
    let effort = |recorded: &Value, used: &Value| {
        let differences = differences(recorded.clone(), used.clone());
        let mut listed = differences.as_array().assert_value().iter();
        let effort = listed.find(|difference| difference["part"] == "nodes.review.effort");
        effort.map(|effort| [effort["recorded"].clone(), effort["used"].clone()])
    };
    for (recorded, used, expected) in [
        (unset(), unset(), None),
        (unset(), review(), Some([default.clone(), json!("low")])),
        (
            unset(),
            reviewed(json!({"effort": null, "harnessVersion": "0.156.0"})),
            Some([default.clone(), default.clone()]),
        ),
        (
            unset(),
            reviewed(json!({"effort": null, "resolvedModels": null})),
            Some([default.clone(), default.clone()]),
        ),
        (
            gateway(json!({"effort": null})),
            gateway(json!({"effort": null, "harnessVersion": null, "resolvedModels": null})),
            None,
        ),
        (
            gateway(json!({"effort": null})),
            gateway(json!({})),
            Some([disabled.clone(), json!("low")]),
        ),
        (
            gateway(json!({"effort": null})),
            unset(),
            Some([disabled, default]),
        ),
    ] {
        assert_eq!(effort(&recorded, &used), expected);
        let swapped = expected.map(|[recorded, used]| [used, recorded]);
        assert_eq!(effort(&used, &recorded), swapped);
    }
    assert_eq!(differences(unset(), unset()), json!([]));
    let unknown = reviewed(json!({"effort": null, "resolvedModels": null}));
    assert_eq!(
        differences(unknown.clone(), unknown),
        json!([
            {"part": "nodes.review.effort", "recorded": {"state": "harness_default"},
                "used": {"state": "harness_default"}},
            {"part": "nodes.review.resolvedModels", "recorded": null, "used": null},
        ])
    );
}

#[test]
fn the_fingerprint_of_a_review_is_that_of_its_conditions() {
    let conditions: Conditions = serde_json::from_value(review()).assert_value();
    let expected = conditions.fingerprint().assert_value();
    let grading = GradingConditions::Review(Box::new(conditions));
    assert_eq!(grading.fingerprint().assert_value(), expected);
}
