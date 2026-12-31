use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::json;

use super::super::test_support::samples::{executed, sample};
use super::*;

#[test]
fn values_are_named_by_their_path_and_documents_by_their_digest() {
    let conditions = json!({
        "graph": {"digest": "a", "spec": {"root": 1}},
        "runtimePlan": {"digest": "b", "plan": {}},
        "nodes": {"worker": {"effort": null, "model": "m"}},
        "command": ["npm", "test"],
    });
    let parts = parts(&conditions).assert_value();
    let expected = [
        ("command", json!(["npm", "test"])),
        ("graph", json!("a")),
        ("nodes.worker.effort", Value::Null),
        ("nodes.worker.model", json!("m")),
        ("runtimePlan", json!("b")),
    ];
    let expected: Parts = expected
        .map(|(name, value)| (name.to_owned(), value))
        .into();
    assert_eq!(parts, expected);
    assert_eq!(unknown_parts(&parts), ["nodes.worker.effort"]);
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
    use PartValue::{Absent, NotReached, Unknown};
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
    ] {
        assert_eq!(agreement(&values), expected, "{values:?}");
    }
}
