//! Problems that are found before a checkout, a warm-up or a run exists.
use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::{Value, json};

use super::fixture::{Fixture, runtime};

pub(super) fn assert_contains(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "missing {part:?} in: {text}");
    }
}

/// The fixture's graph with a push of the run's branch instead of its worker.
pub(super) fn delivering_graph(fixture: &Fixture) -> Value {
    let one_of = |values: &[&str]| json!({"kind": "enum", "values": values});
    let mut fields = serde_json::Map::new();
    for (name, kind) in [
        ("version", one_of(&["v1"])),
        ("mode", one_of(&["push"])),
        ("outcome", one_of(&["pushed", "repair_required"])),
        ("repository", json!({"kind": "string"})),
        ("targetBranch", json!({"kind": "string"})),
        ("headRevision", json!({"kind": "string"})),
        ("headBranch", json!({"kind": "string"})),
    ] {
        fields.insert(name.to_owned(), json!({"required": true, "type": kind}));
    }
    let mut graph = fixture.read("graph.json");
    graph["root"]["children"][0] = json!({
        "kind": "verifier", "name": "deliver", "worker": "builtin.git-delivery.push@1",
        "input": {"kind": "null"}, "output": {"kind": "record", "fields": fields},
        "signals": {"delivery": ["pushed", "repair_required"]},
        "diagnostic": {"kind": "record", "fields": {
            "message": {"required": true, "type": {"kind": "string"}}}},
        "inputBindings": [], "writeBindings": [], "attempts": 1});
    graph["root"]["children"][1]["branches"][0]["when"] = json!({
        "kind": "in", "labels": ["repair_required"],
        "value": {"name": "deliver", "source": "signal", "field": "delivery"}});
    graph
}

/// Saves the graph and a runtime plan for it as the local profile `name`.
pub(super) fn save_profile(fixture: &Fixture, name: &str, definition: (&Value, &Value)) {
    fixture.write("saved-graph.json", definition.0);
    fixture.write("saved-runtime.json", definition.1);
    let output = fixture.zeroshot(&[
        "profile",
        "set",
        name,
        "--graph",
        "saved-graph.json",
        "--runtime-config",
        "saved-runtime.json",
    ]);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
}

pub(super) fn set_default_profile(fixture: &Fixture, name: &str) {
    let output = fixture.zeroshot(&["profile", "default", name]);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_missing_or_broken_scenario_is_refused() {
    let fixture = Fixture::new();
    let problem = fixture.refused(&["absent"]);
    assert_contains(&problem, &["absent", "zeroshot bench list"]);

    let missing = "1234567890123456789012345678901234567890";
    fixture.scenario("broken", json!({"startCommit": missing}));
    let listed = fixture.zeroshot(&["bench", "list"]);
    let listed: Value = serde_json::from_slice(&listed.stdout).assert_value();
    let problem = listed["scenarios"][0]["problem"].as_str().assert_value();
    assert_contains(&fixture.refused(&["broken"]), &[problem]);
}

#[test]
fn malformed_options_are_refused() {
    let fixture = Fixture::new();
    for (arguments, part) in [
        (&["fix", "--tag", "novalue"][..], "KEY=VALUE"),
        (&["fix", "--tag", "=value"], "KEY=VALUE"),
        (&["fix", "--tag", "a=1", "--tag", "a=2"], "more than once"),
        (&["fix", "--experiment", " "], "experiment name"),
        (&["../fix"], "../fix"),
    ] {
        assert_contains(&fixture.refused(arguments), &[part]);
    }
}

#[test]
fn a_branch_in_the_way_of_the_result_branches_is_refused() {
    let fixture = Fixture::new();
    for branch in ["zeroshot-bench", "zeroshot-bench/fix"] {
        fixture.git(&["branch", branch]);
        assert_contains(&fixture.refused(&["fix"]), &[branch, "git branch -m"]);
        fixture.git(&["branch", "--quiet", "-D", branch]);
    }
}

#[test]
fn input_and_runtime_that_do_not_fit_the_graph_are_refused() {
    let fixture = Fixture::new();
    fixture.scenario("fix", json!({"input": {"task": "unexpected"}}));
    fixture.refused(&["fix"]);

    fixture.scenario("fix", json!({}));
    let mut plan = runtime();
    plan["nodes"] = json!({});
    fixture.write("runtime.json", &plan);
    assert_contains(&fixture.refused(&["fix"]), &["worker"]);
}

#[test]
fn a_graph_that_delivers_is_refused() {
    let fixture = Fixture::new();
    let graph = delivering_graph(&fixture);
    let mut plan = runtime();
    plan["nodes"] = json!({"deliver": {"kind": "git_delivery"}});
    save_profile(&fixture, "delivering", (&graph, &plan));
    set_default_profile(&fixture, "delivering");
    for fields in [
        json!({"graph": null, "runtimePlan": null, "profile": "delivering"}),
        json!({"graph": null, "runtimePlan": null}),
    ] {
        fixture.scenario("fix", fields);
        let problem = fixture.refused(&["fix", "--warmup"]);
        let parts = ["\"deliver\"", "profile delivering", "`profile` or `graph`"];
        assert_contains(&problem, &parts);
    }

    fixture.write("graph.json", &graph);
    fixture.write("runtime.json", &plan);
    fixture.scenario("fix", json!({}));
    assert_contains(
        &fixture.refused(&["fix"]),
        &["\"deliver\"", "`profile` or `graph`"],
    );
}

/// The fixture's graph with a script as its worker, which needs an invoice ID.
pub(super) fn script_graph(fixture: &Fixture) -> Value {
    let state = json!({"kind": "record", "fields": {
        "invoiceId": {"required": true, "type": {"kind": "string"}}}});
    let mut graph = fixture.read("graph.json");
    graph["initialInput"] = state.clone();
    graph["root"]["state"] = state.clone();
    let children = graph["root"]["children"].as_array_mut().assert_value();
    children[1]["state"] = state.clone();
    let worker = children[0].as_object_mut().assert_value();
    worker.remove("instructions");
    worker.insert("input".to_owned(), state);
    worker.insert(
        "inputBindings".to_owned(),
        json!([{"target": ["invoiceId"],
            "value": {"source": "state", "path": ["invoiceId"]}}]),
    );
    graph
}

#[test]
fn a_script_with_an_external_effect_is_refused() {
    let fixture = Fixture::new();
    let graph = script_graph(&fixture);
    let script = json!({"kind": "script", "command": ["sh", "-c", "cat > added.txt; echo null"]});
    let mut effect = script.clone();
    effect["effect"] = json!({"namespace": "billing.create-invoice", "keyField": "invoiceId"});
    let (mut plan, mut harmless) = (runtime(), runtime());
    plan["nodes"]["worker"] = effect;
    harmless["nodes"]["worker"] = script;
    save_profile(&fixture, "publishing", (&graph, &plan));
    fixture.write("graph.json", &graph);
    fixture.write("runtime.json", &plan);
    let input = json!({"invoiceId": "invoice-42"});
    let journal = fixture.path("state/script-effects/journal.sqlite3");
    for (fields, origin) in [
        (json!({"input": input}), "in the graph declares"),
        (
            json!({"input": input, "graph": null, "runtimePlan": null, "profile": "publishing"}),
            "in the graph of profile publishing declares",
        ),
    ] {
        fixture.scenario("fix", fields);
        let problem = fixture.refused(&["fix", "--warmup"]);
        let parts = ["\"worker\"", origin, "external `effect`", "`runtimePlan`"];
        assert_contains(&problem, &parts);
        assert!(!journal.exists());
    }

    fixture.write("runtime.json", &harmless);
    fixture.scenario("fix", json!({"input": input}));
    let stored = fixture.sampled(&[]);
    let errors = &stored.errors;
    assert_eq!(stored.sample["outcome"]["status"], "succeeded", "{errors}");
}

#[test]
fn a_saved_profile_supplies_graph_and_runtime() {
    let fixture = Fixture::new();
    let mut plan = runtime();
    plan["nodes"]["worker"]["model"] = json!("saved-model");
    save_profile(&fixture, "plain", (&fixture.read("graph.json"), &plan));
    set_default_profile(&fixture, "plain");
    for (fields, model) in [
        (json!({"graph": null, "runtimePlan": null}), "saved-model"),
        (
            json!({"graph": null, "runtimePlan": null, "profile": "plain"}),
            "saved-model",
        ),
        // The plan of the scenario replaces the saved one.
        (json!({"graph": null}), "gpt-5.6"),
    ] {
        fixture.scenario("fix", fields);
        let stored = fixture.sampled(&[]);
        assert_eq!(
            stored.sample["outcome"]["status"], "succeeded",
            "{}",
            stored.errors
        );
        let arguments = fixture.recorded(&format!("arguments-{}", fixture.turns()));
        assert_contains(&arguments, &[model]);
    }
}
