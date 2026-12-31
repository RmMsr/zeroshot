use std::collections::BTreeSet;

use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::{Value, json};

use super::*;
use crate::native_v2_observability::history::breakdown::ExecutableBreakdown;
use crate::native_v2_candidate::test_support::{full_graph, success_node, success_node_named};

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

/// The plan with a JSON merge patch, in which null removes a field.
fn patched(mut plan: Value, patch: Value) -> Value {
    fn merge(target: &mut Value, patch: Value) {
        let Value::Object(fields) = patch else {
            *target = patch;
            return;
        };
        for (field, value) in fields {
            if value.is_null() {
                target.as_object_mut().assert_value().remove(&field);
            } else {
                merge(&mut target[field], value);
            }
        }
    }
    merge(&mut plan, patch);
    plan
}

fn planned(plan: &Value) -> Conditions {
    planned_with(success_node(), plan)
}

fn planned_with(only_node: Value, plan: &Value) -> Conditions {
    delivered((only_node, plan), DeliveryLevel::Local)
}

fn delivered((only_node, plan): (Value, &Value), delivery: DeliveryLevel) -> Conditions {
    let intent = json!({
        "title": "Benchmark fix",
        "graph": full_graph(vec![only_node]),
        "initialInput": null,
        "runtime": plan,
        "submissionKey": "benchmark-fix",
    });
    let intent = serde_json::from_value(intent).assert_value();
    Conditions::planned(&intent, delivery).assert_value()
}

fn facts(versions: Value) -> ControllerConditions {
    let facts = json!({"harnessVersions": versions, "lessonsDigest": null});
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
                "model": "gpt-5.6", "resolvedModels": null, "effort": "high"},
            "own": {"harness": "claude", "harnessVersion": null, "provider": "anthropic",
                "model": "opus", "resolvedModels": null, "effort": null},
        })
    );

    let both = facts(json!({"codex": "0.155.0", "claude": "2.1.0"}));
    let conditions = planned(&plan()).observed(both);
    let own = &conditions.nodes[&NodeName::new("own").assert_value()];
    assert_eq!(own.harness_version.as_deref(), Some("2.1.0"));
}

/// The breakdown of a run in which these models answered the agent `own`.
fn answered_by(models: Option<&[&str]>) -> RunBreakdown {
    let own = NodeName::new("own").assert_value();
    let mut node = ExecutableBreakdown::unreached(&own, false);
    let model = |name: &&str| ModelId::new(*name).assert_value();
    node.resolved_models = models.map(|models| models.iter().map(model).collect());
    RunBreakdown {
        nodes: vec![NodeBreakdown::Executable(node)],
        busy_ms: None,
    }
}

#[test]
fn an_agent_node_has_the_models_that_its_harness_reported() {
    let resolved = |models| {
        let conditions = planned(&plan()).resolved(Some(&answered_by(models)));
        (
            serde_json::to_value(&conditions.nodes).assert_value(),
            fingerprint(&conditions),
        )
    };
    let (nodes, one) = resolved(Some(&["opus-a"]));
    assert_eq!(nodes["own"]["model"], "opus");
    assert_eq!(nodes["own"]["resolvedModels"], json!(["opus-a"]));
    // The breakdown says nothing about this one, and its requested model is no answer.
    assert_eq!(nodes["inherited"]["resolvedModels"], Value::Null);

    let (_, other) = resolved(Some(&["opus-b"]));
    assert_ne!(one, other);
    let (nodes, both) = resolved(Some(&["opus-b", "opus-a"]));
    assert_eq!(nodes["own"]["resolvedModels"], json!(["opus-a", "opus-b"]));
    assert_eq!(resolved(Some(&["opus-a", "opus-b"])).1, both);
    assert!(both != one && both != other);

    let (nodes, unknown) = resolved(None);
    assert_eq!(nodes["own"]["resolvedModels"], Value::Null);
    let unread = planned(&plan()).resolved(None);
    assert_eq!(fingerprint(&unread), unknown);
    assert_eq!(unread, planned(&plan()));
}

#[test]
fn plans_for_the_same_run_are_equal_conditions() {
    for (setting, one, other) in [
        ("size", json!({"size": null}), json!({"size": "host"})),
        ("concurrency", json!({}), json!({"maxConcurrency": 64})),
        (
            "lane",
            json!({}),
            json!({"nodes": {"inherited": {"lane": {"harness": "codex", "provider": "openai"}}}}),
        ),
        (
            "disabled postmortem",
            json!({"globalAgents": {"postmortem": {"enabled": false}}}),
            json!({"globalAgents": {"postmortem":
                {"enabled": false, "sourceNode": "own", "timeoutMs": 1000}}}),
        ),
        (
            "disabled memory",
            json!({"activeMemory": {"repository": false, "graph": false}}),
            json!({"activeMemory": {"repository": false, "graph": false,
                "nodeInjectionTokens": 1, "hookInjectionTokens": 2}}),
        ),
        (
            "disabled repository memory",
            json!({"activeMemory": {"repository": false, "graph": true}}),
            json!({"activeMemory": {"repository": false, "graph": true,
                "hookInjectionTokens": 2}}),
        ),
        (
            "disabled graph memory",
            json!({"activeMemory": {"repository": true, "graph": false}}),
            json!({"activeMemory": {"repository": true, "graph": false,
                "nodeInjectionTokens": 1}}),
        ),
        (
            "unused run lane",
            json!({"nodes": {"inherited": {"lane": {"harness": "codex", "provider": "openai"}}}}),
            json!({"harness": "hermes", "provider": "openrouter",
                "nodes": {"inherited": {"lane": {"harness": "codex", "provider": "openai"}}}}),
        ),
        (
            "swapped lanes",
            json!({}),
            json!({"harness": "claude", "provider": "anthropic", "nodes": {
                "inherited": {"lane": {"harness": "codex", "provider": "openai"}},
                "own": {"lane": null}}}),
        ),
    ] {
        let one = planned(&patched(plan(), one));
        let other = planned(&patched(plan(), other));
        assert_eq!(one.size.as_str(), "host", "{setting}");
        assert_eq!(
            one.runtime_plan.digest, other.runtime_plan.digest,
            "{setting}"
        );
        assert_eq!(fingerprint(&one), fingerprint(&other), "{setting}");
    }
}

#[test]
fn the_recorded_plan_keeps_the_lane_of_every_node() {
    // The recorded run lane is the one of `own`, so `inherited` has to state the submitted one.
    let conditions = planned(&plan());

    let recorded = serde_json::to_value(&conditions.runtime_plan.plan).assert_value();
    assert_eq!(recorded["harness"], "claude");
    assert_eq!(recorded["provider"], "anthropic");
    assert_eq!(
        recorded["nodes"]["inherited"]["lane"],
        json!({"harness": "codex", "provider": "openai"})
    );
    assert_eq!(recorded["nodes"]["own"].get("lane"), None);
    let nodes = serde_json::to_value(&conditions.nodes).assert_value();
    for (node, harness, provider) in [
        ("inherited", "codex", "openai"),
        ("own", "claude", "anthropic"),
    ] {
        assert_eq!(nodes[node]["harness"], harness, "{node}");
        assert_eq!(nodes[node]["provider"], provider, "{node}");
    }
}

#[test]
fn a_plan_without_agent_nodes_keeps_its_lane() {
    let without_agents = json!({"nodes": {"inherited": null, "own": null}});
    let conditions = planned(&patched(plan(), without_agents));

    assert_eq!(conditions.runtime_plan.plan.lane().harness_name(), "codex");
    assert!(conditions.nodes.is_empty());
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
fn every_delivery_level_has_its_name_and_a_fingerprint_of_its_own() {
    let mut fingerprints = BTreeSet::new();
    for (level, name) in [
        (DeliveryLevel::Local, "local"),
        (DeliveryLevel::Pushed, "pushed"),
        (DeliveryLevel::PullRequest, "pull_request"),
    ] {
        let conditions = delivered((success_node(), &plan()), level);
        let stored = serde_json::to_value(&conditions).assert_value();
        assert_eq!(stored["delivery"], name);
        let read: Conditions = serde_json::from_value(stored).assert_value();
        assert_eq!(read, conditions);
        assert_eq!(fingerprint(&read), fingerprint(&conditions));
        fingerprints.insert(fingerprint(&conditions).as_str().to_owned());
    }
    assert_eq!(fingerprints.len(), 3);
}

#[test]
fn the_fingerprint_changes_with_every_condition_and_survives_storing() {
    // Each case below changes one field only, because the baseline states the memory scopes too.
    let explicit = json!({"activeMemory": {"repository": true, "graph": true}});
    let plan = patched(plan(), explicit);
    let unknown = planned(&plan);
    let baseline = fingerprint(&unknown);

    let known = unknown.clone().observed(facts(json!({"codex": "0.155.0"})));
    assert_ne!(fingerprint(&known), baseline);
    let stored = serde_json::to_vec(&known).assert_value();
    let stored: Conditions = serde_json::from_slice(&stored).assert_value();
    assert_eq!(fingerprint(&stored), fingerprint(&known));

    let lessons = ControllerConditions {
        lessons_digest: Some(baseline.clone()),
        ..facts(json!({}))
    };
    assert_ne!(fingerprint(&unknown.observed(lessons)), baseline);

    let answered = planned(&plan).resolved(Some(&answered_by(Some(&["opus"]))));
    assert_ne!(fingerprint(&answered), baseline);
    let stored = serde_json::to_vec(&answered).assert_value();
    let stored: Conditions = serde_json::from_slice(&stored).assert_value();
    assert_eq!(stored, answered);
    assert_eq!(fingerprint(&stored), fingerprint(&answered));

    let graph = planned_with(success_node_named("other"), &plan);
    assert_ne!(fingerprint(&graph), baseline);

    for change in [
        json!({"maxConcurrency": 1}),
        json!({"nodes": {"own": {"model": "sonnet"}}}),
        json!({"nodes": {"own": {"effort": "low"}}}),
        json!({"nodes": {"own": {"lane": null}}}),
        json!({"nodes": {"inherited": {"lane": {"harness": "codex", "provider": "azure"}}}}),
        json!({"nodes": {"check": {"command": ["false"]}}}),
        json!({"activeMemory": {"repository": false}}),
        json!({"activeMemory": {"nodeInjectionTokens": 1}}),
        json!({"activeMemory": {"hookInjectionTokens": 1}}),
        json!({"globalAgents": {"postmortem": {"timeoutMs": 1000}}}),
    ] {
        let changed = planned(&patched(plan.clone(), change.clone()));
        assert_ne!(fingerprint(&changed), baseline, "{change}");
    }
    // The limit of a scope that is on still counts while the other scope is off.
    for (scopes, limit) in [
        (
            json!({"activeMemory": {"repository": false}}),
            json!({"activeMemory": {"nodeInjectionTokens": 1}}),
        ),
        (
            json!({"activeMemory": {"graph": false}}),
            json!({"activeMemory": {"hookInjectionTokens": 1}}),
        ),
    ] {
        let one_scope = patched(plan.clone(), scopes);
        let limited = patched(one_scope.clone(), limit.clone());
        assert_ne!(
            fingerprint(&planned(&limited)),
            fingerprint(&planned(&one_scope)),
            "{limit}"
        );
    }
}
