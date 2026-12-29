use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::json;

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
    for (name, expected) in [
        ("nodes.worker.model", PartValue::Known(json!("m"))),
        ("nodes.worker.harnessVersion", PartValue::Unknown),
        ("nodes.other.harnessVersion", PartValue::Absent),
        ("host.cores", PartValue::Unknown),
        ("size", PartValue::Known(Value::Null)),
    ] {
        assert_eq!(PartValue::of(Some(&parts), name), expected, "{name}");
        assert_eq!(PartValue::of(None, name), PartValue::Unknown, "{name}");
    }
}
