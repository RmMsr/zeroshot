//! Stored samples with the values that a test is about.
use std::path::PathBuf;

use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::{Value, json};

use crate::native_v2_candidate::test_support::{full_graph, success_node};
use crate::native_v2_cli::bench::sample::{SCHEMA, StoredSample};

/// A stored sample in which every value that can be unknown is unknown.
pub(in crate::native_v2_cli::bench) fn document() -> Value {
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
            "delivery": "pull_request",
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
                "model": "gpt-5.6", "resolvedModels": null, "effort": null,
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
        "loopIterations": null,
        "executions": null,
        "attemptRetries": null,
        "time": null,
        "nodes": null,
        "runId": "01a2af6c-1956-7d03-9e83-2ed49698a8c6",
        "branch": null,
        "headCommit": null,
        "delivery": {"remoteBranch": null, "pullRequest": null, "timeMs": 0},
    })
}

pub(in crate::native_v2_cli::bench) const DAY: u64 = 24 * 60 * 60 * 1_000;
/// 2026-12-28 10:00:00 UTC, the present of the tests.
pub(in crate::native_v2_cli::bench) const NOW: u64 = 1_798_452_000_000;

pub(in crate::native_v2_cli::bench) fn id(number: u64) -> String {
    format!("01a2af6c-1dae-7c02-8e10-{number:012}")
}

/// The baseline sample `number`, one hour old, with all conditions known. `changes` names values by
/// their JSON pointer. The fingerprint is always the one of the conditions.
pub(in crate::native_v2_cli::bench) fn sample(number: u64, changes: Value) -> StoredSample {
    let mut record = document();
    record["id"] = json!(id(number));
    record["startedAt"] = json!(NOW - DAY / 24);
    let node = &mut record["conditions"]["nodes"]["worker"];
    node["harnessVersion"] = json!("0.155.0");
    node["effort"] = json!("high");
    node["resolvedModels"] = json!(["gpt-5.6-sol"]);
    record["conditions"]["activeMemory"]["lessonsDigest"] = json!("e".repeat(64));
    record["host"] = json!({
        "id": "5f0c", "operatingSystem": {"name": "Linux", "version": "44"},
        "cpuModel": "Fast", "cores": 8, "memoryBytes": 1024,
    });
    for (pointer, value) in changes.as_object().assert_value() {
        let (parent, field) = pointer.rsplit_once('/').assert_value();
        record.pointer_mut(parent).assert_value()[field] = value.clone();
    }
    let mut sample: super::super::sample::Sample = serde_json::from_value(record).assert_value();
    if let Some(conditions) = &sample.conditions {
        sample.fingerprint = Some(conditions.fingerprint().assert_value());
    }
    StoredSample {
        path: PathBuf::from("/state/benchmarks/fix").join(&sample.id),
        sample,
    }
}

/// The conditions of an agent node whose plan sets no effort, while everything else is known. `changes`
/// names other values by their field.
pub(in crate::native_v2_cli::bench) fn node(changes: Value) -> Value {
    let mut node = json!({
        "harness": "codex", "harnessVersion": "0.155.0", "provider": "openai",
        "model": "gpt-5.6", "resolvedModels": ["gpt-5.6-sol"], "effort": null,
    });
    for (field, value) in changes.as_object().assert_value() {
        node[field] = value.clone();
    }
    node
}

/// The breakdown of a run whose only node, the worker, had this many executions.
pub(in crate::native_v2_cli::bench) fn executed(executions: u64) -> Value {
    json!([{
        "kind": "step", "node": "worker", "executions": executions, "attemptRetries": 0,
        "time": {"totalMs": null, "agentMs": null, "toolMs": null, "waitingMs": null},
        "tokenUsage": null,
    }])
}

/// A grading with a fingerprint that consists of `configuration`.
pub(in crate::native_v2_cli::bench) fn check(configuration: char, result: Value) -> Value {
    json!({
        "id": "01a2af6c-1dae-7c02-8e10-d83cbcd72ebc",
        "startedAt": NOW,
        "kind": "check",
        "conditions": {"zeroshotVersion": "1.2.3", "target": "local", "command": ["npm", "test"]},
        "fingerprint": String::from(configuration).repeat(64),
        "host": document()["host"],
        "wallTimeMs": 3_600_000,
        "tokenUsage": {"inputTokens": 987_654, "outputTokens": 1, "complete": true},
        "result": result,
    })
}

pub(in crate::native_v2_cli::bench) fn passed() -> Value {
    json!({"status": "passed", "exitCode": 0})
}

pub(in crate::native_v2_cli::bench) fn failed_check() -> Value {
    json!({"status": "failed", "exitCode": 1})
}

pub(in crate::native_v2_cli::bench) fn not_graded() -> Value {
    json!({"status": "not_graded", "reason": "interrupted"})
}

/// The same for a review, whose plan sets no effort for the reviewer.
pub(in crate::native_v2_cli::bench) fn review(configuration: char, counts: [u64; 3]) -> Value {
    let [high, medium, low] = counts;
    let mut grading = check(
        configuration,
        json!({"status": "reviewed", "high": high, "medium": medium, "low": low}),
    );
    grading["kind"] = json!("review");
    grading["conditions"] = document()["conditions"].clone();
    let worker = &mut grading["conditions"]["nodes"]["worker"];
    worker["harnessVersion"] = json!("0.155.0");
    worker["resolvedModels"] = json!(["gpt-5.6-sol"]);
    grading["conditions"]["activeMemory"]["lessonsDigest"] = json!("e".repeat(64));
    grading
}
