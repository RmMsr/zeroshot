//! Runs that do not end by themselves.
use std::fs;

use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::{Value, json};

use super::breakdown::{assert_no_cost, assert_totals_are_sums, node};
use super::fixture::{Fixture, Stored, only_events, signal};

/// The agent waits for ever, together with a child process of its own.
pub(super) const HOLD: &str = "
echo partial > added.txt
sleep 600 &
echo $! > \"$RECORD/child-$TURN\"
touch \"$RECORD/held-$TURN\"
wait
";

fn assert_partial_result(fixture: &Fixture, stored: &Stored) {
    let branch = stored.text("branch");
    let added = fixture.git(&["show", &format!("{branch}:added.txt")]);
    assert_eq!(added, "partial");
    assert_eq!(fixture.checkouts(), Vec::<std::path::PathBuf>::new());
    fixture.assert_no_process_left();
}

#[test]
fn an_interrupt_during_the_measured_run_stores_a_sample() {
    let fixture = Fixture::new();
    fixture.agent(HOLD);
    let started = fixture.started(&[], "held-1");

    started.interrupt();
    let stored = Stored::printed(&started.finish());

    stored.assert_failed("force_stopped");
    assert!(
        stored.errors.contains("interrupted; stopping run"),
        "{}",
        stored.errors
    );
    assert_partial_result(&fixture, &stored);
    // The stopped invocation is still measured.
    let worker = node(&stored.sample, "worker");
    assert_eq!(worker["executions"], 1, "{worker}");
    let time = |field: &str| worker["time"][field].as_u64().assert_value_with(field);
    assert!(time("agentMs") > 0, "{worker}");
    assert_eq!(
        time("totalMs"),
        time("agentMs") + time("toolMs") + time("waitingMs")
    );
    assert_no_cost(&stored.sample);
}

#[test]
fn an_interrupt_during_the_warm_up_stores_nothing() {
    let fixture = Fixture::new();
    fixture.agent(HOLD);
    let started = fixture.started(&["--warmup"], "held-1");

    started.interrupt();
    let output = started.finish();

    assert!(!output.status.success(), "{output:?}");
    let events = only_events(&output);
    assert_eq!(
        events[0],
        json!({"event": "stage_started", "stage": "warmup"})
    );
    let measured = |line: &&Value| line["stage"] != "warmup";
    assert_eq!(events.iter().find(measured), None);
    assert!(String::from_utf8_lossy(&output.stderr).contains("no sample was stored"));
    assert_eq!(fixture.turns(), 1);
    assert_eq!(fixture.stored(), Vec::<std::path::PathBuf>::new());
    assert_eq!(fixture.checkouts(), Vec::<std::path::PathBuf>::new());
    assert_eq!(fixture.result_branches(), Vec::<String>::new());
    fixture.assert_no_process_left();
}

#[test]
fn a_killed_controller_ends_the_benchmark_with_a_sample() {
    let fixture = Fixture::new();
    fixture.agent(HOLD);
    let started = fixture.started(&[], "held-1");

    for controller in fixture.controllers() {
        signal(controller, libc::SIGKILL).assert_value();
    }
    let stored = Stored::printed(&started.finish());

    stored.assert_failed("controller_lost");
    assert_partial_result(&fixture, &stored);
    // Taking over the dead controller ends the run with a reason of its own.
    let status = fixture.zeroshot(&["status", stored.text("runId")]);
    let status: Value = serde_json::from_slice(&status.stdout).assert_value();
    let recorded = &status["status"]["terminalResult"]["reason"];
    assert_eq!(recorded, "runtime_lost", "{status}");
    // Its measurement died with the controller; only the total is still known.
    let worker = node(&stored.sample, "worker");
    assert!(worker["time"]["totalMs"].as_u64() > Some(0), "{worker}");
    for part in ["agentMs", "toolMs", "waitingMs"] {
        assert_eq!(worker["time"][part], Value::Null, "{worker}");
        assert_eq!(stored.sample["time"][part], Value::Null, "{worker}");
    }
}

#[test]
fn a_controller_killed_after_a_measured_invocation_loses_only_what_is_unknown() {
    let fixture = Fixture::new();
    // The node takes no string, so a second process has to correct the answer of the first.
    let rejected = "if [ \"$TURN\" = 1 ]; then echo '\"no\"' > \"$RECORD/answer-1\"; exit 0; fi";
    fixture.agent(&format!("{rejected}\n{HOLD}"));
    let started = fixture.started(&[], "held-2");

    for controller in fixture.controllers() {
        signal(controller, libc::SIGKILL).assert_value();
    }
    let stored = Stored::printed(&started.finish());

    stored.assert_failed("controller_lost");
    assert_partial_result(&fixture, &stored);
    let worker = node(&stored.sample, "worker");
    assert_eq!(worker["executions"], 1, "{worker}");
    for measured in [worker, &stored.sample] {
        let time = &measured["time"];
        assert!(time["totalMs"].as_u64() > Some(0), "{measured}");
        for part in ["agentMs", "toolMs", "waitingMs"] {
            assert_eq!(time[part], Value::Null, "{measured}");
        }
        // The tokens of the first process are known.
        let usage = &measured["tokenUsage"];
        assert_eq!(usage["inputTokens"], 100, "{measured}");
        assert_eq!(usage["complete"], false, "{measured}");
    }
    assert_totals_are_sums(&stored.sample);
}

#[test]
fn a_run_that_waits_for_an_answer_ends_as_suspended() {
    let fixture = Fixture::new();
    fixture.agent("echo partial > added.txt");
    let mut graph = fixture.read("graph.json");
    let state = json!({"kind": "record", "fields": {
        "text": {"required": true, "type": {"kind": "string"}}}});
    graph["initialInput"] = state.clone();
    graph["root"]["state"] = state.clone();
    let decided = json!({"kind": "in", "labels": ["approved"],
        "value": {"source": "signal", "name": "approval", "field": "decision"}});
    let children = graph["root"]["children"].as_array_mut().assert_value();
    children[1]["state"] = state.clone();
    children[1]["otherwise"] = json!({
        "kind": "verifier", "name": "approval", "worker": "builtin.request.ask@1",
        "input": state, "signals": {"decision": ["approved", "rejected"]},
        "output": {"kind": "record", "fields": {}},
        "diagnostic": {"kind": "record", "fields": {
            "message": {"required": true, "type": {"kind": "string"}}}},
        "inputBindings": [{"target": ["text"], "value": {"source": "state", "path": ["text"]}}],
        "writeBindings": [], "attempts": 1});
    children.push(json!({
        "kind": "choice", "name": "result", "state": state, "promotedStatePaths": [],
        "branches": [{"when": decided, "node": {"kind": "succeed", "name": "done",
            "output": {"kind": "null"}, "bindings": []}}],
        "otherwise": {"kind": "fail", "name": "rejected", "reason": "rejected"}}));
    fixture.write("graph.json", &graph);
    let mut plan = fixture.read("runtime.json");
    plan["nodes"]["approval"] = json!({"kind": "request"});
    plan["workspaceCheckpoints"] = json!(true);
    fixture.write("runtime.json", &plan);
    fixture.scenario("fix", json!({"input": {"text": "Approve?"}}));

    let stored = fixture.sampled(&[]);

    stored.assert_failed("suspended");
    assert_partial_result(&fixture, &stored);
    let status = fixture.zeroshot(&["status", stored.text("runId")]);
    let status: Value = serde_json::from_slice(&status.stdout).assert_value();
    assert_eq!(status["status"]["phase"], "finished", "{status}");
    assert!(fs::metadata(stored.patch()).assert_value().len() > 0);
    for part in [
        "totalMs",
        "agentMs",
        "toolMs",
        "waitingMs",
        "outsideNodesMs",
    ] {
        assert!(stored.sample["time"][part].is_u64(), "{}", stored.sample);
    }
    let approval = node(&stored.sample, "approval");
    let waited = approval["time"]["waitingMs"].as_u64().assert_value();
    assert!(waited > 0, "{approval}");
    assert_eq!(
        approval["time"],
        json!({"totalMs": waited, "agentMs": 0, "toolMs": 0, "waitingMs": waited})
    );
    assert_eq!(approval["tokenUsage"], Value::Null, "{approval}");
    assert_totals_are_sums(&stored.sample);
}
