use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::{Value, json};

use super::*;
use crate::native_v2_candidate::test_support::{full_graph, success_node};

fn plan() -> Value {
    json!({
        "harness": "codex", "provider": "openai", "size": "host",
        "nodes": {
            "inherited": {"kind": "agent", "model": "gpt-5.6", "effort": "high"},
            "own": {"kind": "agent", "model": "opus",
                "lane": {"harness": "claude", "provider": "anthropic"}},
            "check": {"kind": "script", "command": ["true"]},
        },
    })
}

fn planned(plan: &Value) -> Conditions {
    let intent = json!({
        "title": "Benchmark fix",
        "graph": full_graph(vec![success_node()]),
        "initialInput": null,
        "runtime": plan,
        "submissionKey": "benchmark-fix",
    });
    Conditions::planned(&serde_json::from_value(intent).assert_value()).assert_value()
}

fn facts(versions: Value) -> ControllerConditions {
    let facts = json!({"harnessVersions": versions, "lessonsDigest": "a".repeat(64)});
    serde_json::from_value(facts).assert_value()
}

fn fingerprint(conditions: &Conditions) -> Sha256Digest {
    conditions.fingerprint().assert_value()
}

#[test]
fn each_agent_node_has_its_effective_harness_and_that_harness_version() {
    let conditions = planned(&plan()).observed(facts(json!({"codex": "0.155.0"})));

    let nodes = serde_json::to_value(&conditions.nodes).assert_value();
    assert_eq!(
        nodes,
        json!({
            "inherited": {"harness": "codex", "harnessVersion": "0.155.0", "provider": "openai",
                "model": "gpt-5.6", "effort": "high"},
            "own": {"harness": "claude", "harnessVersion": null, "provider": "anthropic",
                "model": "opus", "effort": null},
        })
    );

    let both = facts(json!({"codex": "0.155.0", "claude": "2.1.0"}));
    let conditions = planned(&plan()).observed(both);
    let own = &conditions.nodes[&NodeName::new("own").assert_value()];
    assert_eq!(own.harness_version.as_deref(), Some("2.1.0"));
}

#[test]
fn an_omitted_size_equals_the_stated_host_size() {
    let stated = planned(&plan());
    let mut omitted = plan();
    omitted.as_object_mut().assert_value().remove("size");
    let omitted = planned(&omitted);

    assert_eq!(omitted.size.as_str(), "host");
    assert_eq!(omitted.runtime_plan.digest, stated.runtime_plan.digest);
    assert_eq!(fingerprint(&omitted), fingerprint(&stated));
}

#[test]
fn the_digests_cover_what_is_stored_beside_them() {
    let conditions = planned(&plan());
    assert_eq!(
        conditions.graph.digest,
        sorted_digest(&conditions.graph.spec).assert_value()
    );
    assert_eq!(
        conditions.runtime_plan.digest,
        sorted_digest(&conditions.runtime_plan.plan).assert_value()
    );
}

#[test]
fn the_fingerprint_changes_with_every_condition_and_survives_storing() {
    let unknown = planned(&plan());
    let known = unknown.clone().observed(facts(json!({"codex": "0.155.0"})));
    assert_ne!(fingerprint(&known), fingerprint(&unknown));
    let stored = serde_json::to_vec(&known).assert_value();
    let stored: Conditions = serde_json::from_slice(&stored).assert_value();
    assert_eq!(fingerprint(&stored), fingerprint(&known));

    for (place, value) in [
        ("/nodes/own/model", json!("sonnet")),
        ("/nodes/own/effort", json!("low")),
        ("/nodes/check/command", json!(["false"])),
        ("/activeMemory", json!({"repository": false, "graph": true})),
    ] {
        let mut changed = plan();
        changed["activeMemory"] = json!({"repository": true, "graph": true});
        let (parent, field) = place.rsplit_once('/').assert_value();
        changed.pointer_mut(parent).assert_value()[field] = value;
        assert_ne!(
            fingerprint(&planned(&changed)),
            fingerprint(&unknown),
            "{place}"
        );
    }
}
