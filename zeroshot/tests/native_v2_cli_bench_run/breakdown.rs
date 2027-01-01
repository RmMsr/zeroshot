//! What a sample says about each node, and that its totals are the sums over the nodes.
use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::{Value, json};

use super::fixture::{Fixture, agent_binding, runtime};

/// Less than the 0.32 seconds that a tool call takes in `agent.py`, because each measurement drops
/// its fraction of a millisecond.
const TOOL_MS: u64 = 300;

pub(super) fn node<'a>(sample: &'a Value, name: &str) -> &'a Value {
    sample["nodes"]
        .as_array()
        .assert_value()
        .iter()
        .find(|node| node["node"] == name)
        .assert_value_with(name)
}

/// The sum of a field over all nodes that have it, or `None` as soon as one of them is null.
fn sum(sample: &Value, pointer: &str) -> Option<u64> {
    let nodes = sample["nodes"].as_array().assert_value();
    let values = nodes.iter().filter_map(|node| node.pointer(pointer));
    values.map(Value::as_u64).sum()
}

pub(super) fn assert_totals_are_sums(sample: &Value) {
    for field in [
        "/executions",
        "/attemptRetries",
        "/loopIterations",
        "/retries",
        "/time/totalMs",
        "/time/agentMs",
        "/time/toolMs",
        "/time/waitingMs",
        "/tokenUsage/inputTokens",
        "/tokenUsage/outputTokens",
    ] {
        let total = sample.pointer(field).assert_value_with(field);
        assert_eq!(total.as_u64(), sum(sample, field), "{field}: {sample}");
    }
    let nodes = sample["nodes"].as_array().assert_value();
    let complete = nodes
        .iter()
        .filter_map(|node| node["tokenUsage"]["complete"].as_bool())
        .all(|complete| complete);
    assert_eq!(sample["tokenUsage"]["complete"], complete, "{sample}");
}

/// Holds for every graph without parallel nodes.
fn assert_time_fills_the_wall_time(sample: &Value) {
    let time = |field: &str| sample["time"][field].as_u64().assert_value_with(field);
    let outside = time("outsideNodesMs");
    assert_eq!(sample["wallTimeMs"], time("totalMs") + outside, "{sample}");
    let parts = time("agentMs") + time("toolMs") + time("waitingMs");
    assert_eq!(sample["wallTimeMs"], parts + outside, "{sample}");
}

pub(super) fn assert_no_cost(value: &Value) {
    assert!(!value.to_string().contains("\"cost\""), "{value}");
}

/// A worker and a check that accepts the third round.
fn review_loop(fixture: &Fixture) {
    let mut graph = fixture.read("graph.json");
    let worker = graph["root"]["children"][0].clone();
    let done = json!({"kind": "in", "labels": ["yes"],
        "value": {"source": "signal", "name": "check", "field": "done"}});
    graph["root"]["children"] = json!([
        {"kind": "loop", "name": "review", "state": {"kind": "null"}, "maxIterations": 5,
         "promotedStatePaths": [], "until": done,
         "body": {"kind": "seq", "name": "round", "state": {"kind": "null"},
            "promotedStatePaths": [], "children": [worker,
            {"kind": "verifier", "name": "check", "worker": "agent.check@1",
             "instructions": "Check the round.", "input": {"kind": "null"},
             "output": {"kind": "null"}, "signals": {"done": ["yes", "no"]},
             "diagnostic": {"kind": "null"}, "inputBindings": [], "writeBindings": [],
             "attempts": 1}]}},
        {"kind": "choice", "name": "result", "state": {"kind": "null"},
         "promotedStatePaths": [],
         "branches": [{"when": done, "node": {"kind": "succeed", "name": "done",
            "output": {"kind": "null"}, "bindings": []}}],
         "otherwise": {"kind": "fail", "name": "failed", "reason": "check_failed"}}
    ]);
    fixture.write("graph.json", &graph);
    let mut plan = runtime();
    plan["nodes"]["check"] = agent_binding();
    fixture.write("runtime.json", &plan);
}

#[test]
fn repeated_loop_rounds_are_retries_and_node_values_add_up() {
    let fixture = Fixture::new();
    review_loop(&fixture);
    fixture.tool("timed");

    let stored = fixture.sampled(&[]);

    let sample = &stored.sample;
    assert_eq!(
        sample["outcome"]["status"], "succeeded",
        "{}",
        stored.errors
    );
    assert_eq!(fixture.turns(), 6);
    let names: Vec<_> = sample["nodes"].as_array().assert_value().iter().collect();
    let names: Vec<_> = names
        .iter()
        .map(|node| (node["kind"].as_str(), node["node"].as_str()))
        .collect();
    let expected = [
        ("loop", "review"),
        ("step", "worker"),
        ("verifier", "check"),
    ];
    assert_eq!(names, expected.map(|(kind, name)| (Some(kind), Some(name))));
    assert_eq!(
        node(sample, "review"),
        &json!({"kind": "loop", "node": "review", "loopIterations": 3, "retries": 2})
    );
    for name in ["worker", "check"] {
        let node = node(sample, name);
        assert_eq!(node["executions"], 3, "{node}");
        assert_eq!(node["attemptRetries"], 0, "{node}");
        assert_eq!(node["tokenUsage"]["inputTokens"], 300, "{node}");
        let tool = node["time"]["toolMs"].as_u64().assert_value();
        let total = node["time"]["totalMs"].as_u64().assert_value();
        assert!(tool >= 3 * TOOL_MS && tool < total, "{node}");
    }
    assert_eq!(sample["retries"], 2);
    assert_eq!(sample["loopIterations"], 3);
    assert_eq!(sample["executions"], 6);
    assert_eq!(sample["tokenUsage"]["outputTokens"], 42);
    assert_totals_are_sums(sample);
    assert_time_fills_the_wall_time(sample);
    assert_no_cost(sample);
}

#[test]
fn a_tool_call_without_a_start_leaves_agent_and_tool_time_unknown() {
    let fixture = Fixture::new();
    fixture.tool("completed-only");

    let stored = fixture.sampled(&[]);

    let sample = &stored.sample;
    for time in [&sample["time"], &node(sample, "worker")["time"]] {
        assert_eq!(time["agentMs"], Value::Null, "{sample}");
        assert_eq!(time["toolMs"], Value::Null, "{sample}");
        let waiting = time["waitingMs"].as_u64().assert_value();
        assert!(waiting < time["totalMs"].as_u64().assert_value());
    }
    assert_totals_are_sums(sample);
}

#[test]
fn a_repeated_attempt_is_no_loop_retry() {
    let fixture = Fixture::new();
    review_loop(&fixture);
    let mut graph = fixture.read("graph.json");
    graph["root"]["children"][0]["body"]["children"][1]["attempts"] = json!(2);
    fixture.write("graph.json", &graph);
    // The second turn is the check of the first round. The adapter itself resumes a session that was
    // cut once, so only a second cut makes the attempt fail and the graph repeat it.
    fixture.agent("case \"$TURN\" in 2|3) exit 1 ;; esac");

    let stored = fixture.sampled(&[]);

    let sample = &stored.sample;
    assert_eq!(
        sample["outcome"]["status"], "succeeded",
        "{}",
        stored.errors
    );
    let check = node(sample, "check");
    assert_eq!(check["executions"], 4, "{sample}");
    assert_eq!(check["attemptRetries"], 1, "{sample}");
    assert_eq!(node(sample, "worker")["attemptRetries"], 0, "{sample}");
    assert_eq!(sample["attemptRetries"], 1);
    assert_eq!(sample["loopIterations"], 3);
    assert_eq!(sample["retries"], 2);
    // The failed attempt reported no usage.
    assert_eq!(check["tokenUsage"]["complete"], false, "{sample}");
    assert_eq!(sample["tokenUsage"]["complete"], false, "{sample}");
    assert_totals_are_sums(sample);
    assert_time_fills_the_wall_time(sample);
}

#[test]
fn a_failed_run_lists_the_nodes_it_never_reached() {
    let fixture = Fixture::new();
    review_loop(&fixture);
    fixture.agent("exit 1");

    let stored = fixture.sampled(&[]);

    let sample = &stored.sample;
    assert_eq!(sample["outcome"]["status"], "failed", "{sample}");
    assert_eq!(node(sample, "worker")["executions"], 1);
    assert_eq!(
        node(sample, "check"),
        &json!({
            "kind": "verifier", "node": "check", "executions": 0, "attemptRetries": 0,
            "time": {"totalMs": 0, "agentMs": 0, "toolMs": 0, "waitingMs": 0},
            "tokenUsage": null,
        })
    );
    assert_eq!(node(sample, "review")["loopIterations"], 1);
    assert_eq!(sample["retries"], 0);
    assert_time_fills_the_wall_time(sample);
    assert_no_cost(sample);
}
