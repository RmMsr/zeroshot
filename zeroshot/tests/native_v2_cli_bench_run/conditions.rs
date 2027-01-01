//! Samples record what their run started with, and equal conditions have the same fingerprint.
use std::fs;

use openengine_cluster_protocol::{GraphSpec, RuntimePlan};
use openengine_cluster_testkit::assertions::AssertValue;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::fixture::{Fixture, agent_binding};

/// The documented digest: SHA-256 over compact JSON, whose keys `Value` keeps sorted.
pub(super) fn sorted_digest(value: &Value) -> String {
    format!("{:x}", Sha256::digest(value.to_string()))
}

/// The form in which Zeroshot stores a file: different spellings of one content look the same.
fn normalized<T: DeserializeOwned + Serialize>(file: Value) -> Value {
    let content: T = serde_json::from_value(file).assert_value();
    serde_json::to_value(content).assert_value()
}

/// The conditions of a run with the graph and runtime files of the unchanged fixture.
pub(super) fn expected(fixture: &Fixture) -> Value {
    let graph = normalized::<GraphSpec>(fixture.read("graph.json"));
    let mut plan = fixture.read("runtime.json");
    // A benchmark never learns from its runs.
    plan["globalAgents"] = json!({"postmortem": {"enabled": false}});
    plan["maxConcurrency"] = json!(64);
    let plan = normalized::<RuntimePlan>(plan);
    json!({
        "zeroshotVersion": env!("CARGO_PKG_VERSION"),
        "target": "local",
        "delivery": "local",
        "size": "host",
        "graph": {"digest": sorted_digest(&graph), "spec": graph},
        "runtimePlan": {"digest": sorted_digest(&plan), "plan": plan},
        "activeMemory": {
            "repository": false,
            "graph": false,
            "lessonsDigest": sorted_digest(&json!([])),
        },
        "nodes": {"worker": {
            "harness": "codex",
            "harnessVersion": "0.178.0",
            "provider": "openai",
            "model": "gpt-5.6",
            // Codex names no model, and the requested one is no substitute.
            "resolvedModels": null,
            "effort": "high",
        }},
    })
}

/// The host as the system's own files describe it, with the ID that the state folder keeps.
pub(super) fn this_host(fixture: &Fixture) -> Value {
    let read = |path: &str| fs::read_to_string(path).unwrap_or_default();
    let field = |contents: &str, name: &str, separator: char| {
        let value = contents.lines().find_map(|line| {
            let (field, value) = line.split_once(separator)?;
            (field.trim() == name).then(|| value.trim().trim_matches('"').to_owned())
        });
        value.filter(|value| !value.is_empty())
    };
    let release = read("/etc/os-release");
    let memory = field(&read("/proc/meminfo"), "MemTotal", ':').assert_value();
    let memory: u64 = memory.trim_end_matches(" kB").parse().assert_value();
    let id = fs::read_to_string(fixture.path("state/benchmarks/host.id")).assert_value();
    json!({
        "id": id.trim(),
        "operatingSystem": {
            "name": field(&release, "NAME", '=').unwrap_or_else(|| "Linux".to_owned()),
            "version": field(&release, "VERSION_ID", '='),
        },
        "cpuModel": field(&read("/proc/cpuinfo"), "model name", ':'),
        "cores": std::thread::available_parallelism().assert_value().get(),
        "memoryBytes": memory * 1024,
    })
}

#[test]
fn a_failed_run_stores_its_conditions_too() {
    let fixture = Fixture::new();
    fixture.agent("exit 1");

    let stored = fixture.sampled(&[]);

    stored.assert_failed("worker_failed");
    assert_eq!(stored.sample["conditions"], expected(&fixture));
}

#[test]
fn only_a_condition_changes_the_fingerprint() {
    let fixture = Fixture::new();
    let first = fixture.sampled(&[]);
    let labelled = fixture.sampled(&["--experiment", "other", "--tag", "key=value"]);
    assert_ne!(labelled.text("id"), first.text("id"));
    assert_eq!(labelled.text("fingerprint"), first.text("fingerprint"));
    assert_eq!(labelled.sample["host"], first.sample["host"]);
    let mut fingerprints = vec![first.text("fingerprint").to_owned()];
    let mut assert_new = |change: &str| {
        let fingerprint = fixture.sampled(&[]).text("fingerprint").to_owned();
        assert!(!fingerprints.contains(&fingerprint), "{change}");
        fingerprints.push(fingerprint);
    };

    for (field, value) in [("model", json!("gpt-5.6-mini")), ("effort", Value::Null)] {
        let mut plan = fixture.read("runtime.json");
        let mut binding = agent_binding();
        if value.is_null() {
            binding.as_object_mut().assert_value().remove(field);
        } else {
            binding[field] = value;
        }
        plan["nodes"]["worker"] = binding;
        fixture.write("runtime.json", &plan);
        assert_new(field);
    }
    let mut graph = fixture.read("graph.json");
    graph["root"]["children"][0]["instructions"] = json!("Work in another way.");
    fixture.write("graph.json", &graph);
    assert_new("graph");
    fixture.codex_version("0.179.0");
    assert_new("harness version");
}

#[test]
fn the_host_name_is_not_in_the_sample() {
    let fixture = Fixture::new();
    let stored = fixture.sampled(&[]);

    let name = fs::read_to_string("/proc/sys/kernel/hostname").assert_value();
    let mut texts = Vec::new();
    collect_texts(&stored.sample, &mut texts);
    // Whole words only: a short host name can be a part of an unrelated value.
    let found = texts
        .iter()
        .flat_map(|text| text.split_whitespace())
        .find(|word| *word == name.trim());
    assert_eq!(found, None);
}

fn collect_texts<'a>(value: &'a Value, texts: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => texts.push(text),
        Value::Array(values) => values.iter().for_each(|value| collect_texts(value, texts)),
        Value::Object(fields) => fields
            .values()
            .for_each(|value| collect_texts(value, texts)),
        _ => {}
    }
}
