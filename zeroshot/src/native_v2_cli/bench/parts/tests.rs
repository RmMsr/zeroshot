use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::json;

use super::super::test_support::samples::{executed, node, sample};
use super::*;

#[test]
fn values_are_named_by_their_path_and_documents_by_their_digest() {
    let conditions = json!({
        "graph": {"digest": "a", "spec": {"root": 1}},
        "runtimePlan": {"digest": "b", "plan": {}},
        "nodes": {"worker": {"effort": null, "harnessVersion": null, "model": "m"}},
        "command": ["npm", "test"],
    });
    let parts = parts(&conditions).assert_value();
    let expected = [
        ("command", json!(["npm", "test"])),
        ("graph", json!("a")),
        ("nodes.worker.effort", Value::Null),
        ("nodes.worker.harnessVersion", Value::Null),
        ("nodes.worker.model", json!("m")),
        ("runtimePlan", json!("b")),
    ];
    let expected: Parts = expected
        .map(|(name, value)| (name.to_owned(), value))
        .into();
    assert_eq!(parts, expected);
    let unknown = unknown_parts(&part_values(parts));
    assert_eq!(unknown, ["nodes.worker.harnessVersion"]);
}

#[test]
fn known_unknown_and_absent_are_different() {
    let parts = parts(&json!({
        "nodes": {"worker": {"harnessVersion": null, "model": "m"}},
        "host": {"cores": null},
        "size": null,
    }))
    .assert_value();
    let values = part_values(parts);
    for (name, expected) in [
        ("nodes.worker.model", PartValue::Known(json!("m"))),
        ("nodes.worker.harnessVersion", PartValue::Unknown),
        ("nodes.other.harnessVersion", PartValue::Absent),
        ("host.cores", PartValue::Unknown),
        ("size", PartValue::Known(Value::Null)),
    ] {
        assert_eq!(PartValue::of(Some(&values), name), expected, "{name}");
        assert_eq!(PartValue::of(None, name), PartValue::Unknown, "{name}");
    }
}

#[test]
fn only_a_breakdown_shows_that_a_node_was_not_reached() {
    const RESOLVED: &str = "/conditions/nodes/worker/resolvedModels";
    let known = PartValue::Known(json!(["m"]));
    for (nodes, models, expected) in [
        (executed(0), Value::Null, PartValue::NotReached),
        (executed(1), Value::Null, PartValue::Unknown),
        (Value::Null, Value::Null, PartValue::Unknown),
        (json!([]), Value::Null, PartValue::Unknown),
        (executed(1), json!(["m"]), known),
    ] {
        let stored = sample(1, json!({"/nodes": nodes, RESOLVED: models}));
        let values = conditions(&stored.sample).assert_value();
        let found = PartValue::of(values.as_ref(), "nodes.worker.resolvedModels");
        assert_eq!(found, expected, "{nodes}");
    }
    let unknown = sample(1, json!({"/conditions": null, "/nodes": executed(0)}));
    assert_eq!(conditions(&unknown.sample).assert_value(), None);
}

#[test]
fn an_unknown_value_confirms_nothing_and_a_missing_part_differs() {
    use PartValue::{Absent, HarnessDefault, NotReached, ReasoningNotEnabled, Unknown};
    let known = |value: &str| PartValue::Known(json!(value));
    for (values, expected) in [
        (vec![known("a"), known("a")], Agreement::Equal),
        (vec![Absent, Absent], Agreement::Equal),
        (vec![known("a"), known("b")], Agreement::Differs),
        (vec![known("a"), Absent], Agreement::Differs),
        (vec![Unknown, Absent], Agreement::Differs),
        (vec![known("a"), Unknown, known("b")], Agreement::Differs),
        (vec![known("a"), Unknown], Agreement::Unconfirmed),
        (vec![Unknown, known("a")], Agreement::Unconfirmed),
        (vec![Unknown, Unknown], Agreement::Unconfirmed),
        (vec![NotReached, known("a")], Agreement::Equal),
        (vec![NotReached, NotReached], Agreement::Equal),
        (vec![NotReached, Absent], Agreement::Equal),
        (vec![NotReached, Unknown], Agreement::Unconfirmed),
        (vec![known("a"), NotReached, known("b")], Agreement::Differs),
        (vec![HarnessDefault, known("a")], Agreement::Differs),
        (
            vec![HarnessDefault, ReasoningNotEnabled],
            Agreement::Differs,
        ),
        (vec![HarnessDefault, Absent], Agreement::Differs),
        (vec![HarnessDefault, HarnessDefault], Agreement::Unconfirmed),
        (vec![ReasoningNotEnabled, known("a")], Agreement::Differs),
        (vec![ReasoningNotEnabled, Absent], Agreement::Differs),
        (
            vec![ReasoningNotEnabled, ReasoningNotEnabled],
            Agreement::Equal,
        ),
    ] {
        assert_eq!(value_agreement(&values), expected, "{values:?}");
    }
}

#[test]
fn an_effort_that_is_not_set_is_named_by_what_the_lane_makes_of_it() {
    let known = PartValue::Known(json!("high"));
    for (harness, provider, effort, expected) in [
        ("codex", "openai", Value::Null, PartValue::HarnessDefault),
        ("pi", "openai", Value::Null, PartValue::HarnessDefault),
        ("pi", "gateway", Value::Null, PartValue::ReasoningNotEnabled),
        ("pi", "gateway", json!("high"), known),
        (
            "opencode",
            "gateway",
            Value::Null,
            PartValue::HarnessDefault,
        ),
        // A later version, or a build with other harnesses, stored these.
        ("future", "gateway", Value::Null, PartValue::HarnessDefault),
        ("pi", "future", Value::Null, PartValue::HarnessDefault),
    ] {
        let mut stored = node(json!({"harness": harness, "provider": provider, "effort": effort}));
        let nodes = |node: &Value| json!({ "/conditions/nodes": {"worker": node} });
        let recorded = sample(1, nodes(&stored)).sample;
        // Before resolved models were recorded.
        stored
            .as_object_mut()
            .assert_value()
            .remove("resolvedModels");
        let earlier = sample(2, nodes(&stored)).sample;
        for sample in [recorded, earlier] {
            let values = conditions(&sample).assert_value();
            let found = PartValue::of(values.as_ref(), "nodes.worker.effort");
            assert_eq!(found, expected, "{harness} {provider}");
            // It is stored as before.
            let record = serde_json::to_value(&sample).assert_value();
            assert_eq!(record["conditions"]["nodes"]["worker"]["effort"], effort);
        }
    }
}
