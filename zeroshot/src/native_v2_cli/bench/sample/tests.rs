use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
use serde_json::{Value, json};

use super::super::test_support::samples::{document, review};
use super::*;

/// The same with a value in every field that a breakdown fills.
fn broken_down() -> Value {
    let mut document = document();
    document["retries"] = json!(1);
    document["loopIterations"] = json!(2);
    document["executions"] = json!(2);
    document["attemptRetries"] = json!(0);
    document["time"] = json!({"totalMs": 900, "agentMs": null, "toolMs": null, "waitingMs": 20,
        "outsideNodesMs": 178});
    document["cost"] = json!({"usd": 0.0123, "complete": false});
    document["nodes"] = json!([
        {"kind": "loop", "node": "review", "loopIterations": 2, "retries": 1},
        {"kind": "step", "node": "worker", "executions": 2, "attemptRetries": 0,
         "time": {"totalMs": 900, "agentMs": null, "toolMs": null, "waitingMs": 20},
         "tokenUsage": {"inputTokens": 5, "outputTokens": 1, "complete": true},
         "cost": {"usd": 0.0123, "complete": false}},
        {"kind": "verifier", "node": "check", "executions": 0, "attemptRetries": 0,
         "time": {"totalMs": 0, "agentMs": 0, "toolMs": 0, "waitingMs": 0}, "tokenUsage": null},
    ]);
    document
}

#[test]
fn unknown_values_are_stored_as_null() {
    let sample: Sample = serde_json::from_value(document()).assert_value();
    assert_eq!(serde_json::to_value(&sample).assert_value(), document());
}

#[test]
fn a_broken_down_sample_reads_back_as_it_was_stored() {
    let sample: Sample = serde_json::from_value(broken_down()).assert_value();
    let stored = serde_json::to_value(&sample).assert_value();
    let usage = &stored["nodes"][1]["tokenUsage"];
    assert_eq!(usage["inputTokens"], 5, "{usage}");
    let mut expected = broken_down();
    expected["nodes"][1]["tokenUsage"] = usage.clone();
    assert_eq!(stored, expected);
}

#[test]
fn a_sample_from_an_earlier_version_has_unknown_values() {
    let conditions = ["conditions", "fingerprint", "host"];
    let breakdown = [
        "loopIterations",
        "executions",
        "attemptRetries",
        "time",
        "nodes",
    ];
    // The first version had neither, the second one the breakdown only.
    for missing in [[&conditions[..], &breakdown].concat(), conditions.to_vec()] {
        let mut old = document();
        let mut expected = document();
        // They could not deliver, so this is known.
        old.as_object_mut()
            .assert_value()
            .remove("delivery")
            .assert_value();
        for field in missing {
            old.as_object_mut()
                .assert_value()
                .remove(field)
                .assert_value();
            expected[field] = Value::Null;
        }
        let sample: Sample = serde_json::from_value(old).assert_value();
        assert_eq!(serde_json::to_value(&sample).assert_value(), expected);
    }

    // The third version did not record the resolved models, neither of the run nor of a review.
    let mut grading = review('f', [0, 0, 1]);
    grading["tokenUsage"] = Value::Null;
    grading["conditions"]["nodes"]["worker"]["resolvedModels"] = Value::Null;
    let mut expected = document();
    expected["gradings"] = json!([grading]);
    let mut old = expected.clone();
    for place in ["/conditions", "/gradings/0/conditions"] {
        let nodes = old.pointer_mut(&format!("{place}/nodes/worker"));
        let node = nodes.assert_value().as_object_mut().assert_value();
        node.remove("resolvedModels").assert_value();
    }
    let sample: Sample = serde_json::from_value(old).assert_value();
    // Both fingerprints stay as they were stored.
    assert_eq!(serde_json::to_value(&sample).assert_value(), expected);
}

#[test]
fn conditions_that_hold_only_the_delivery_are_unknown() {
    let mut old = document();
    old["conditions"] = json!({"delivery": "pushed"});
    old.as_object_mut().assert_value().remove("host");
    let mut expected = document();
    expected["conditions"] = Value::Null;
    expected["host"] = Value::Null;
    let sample: Sample = serde_json::from_value(old).assert_value();
    assert_eq!(serde_json::to_value(&sample).assert_value(), expected);
}

#[test]
fn unknown_fields_are_rejected_at_every_level() {
    for place in [
        "",
        "/scenario",
        "/outcome",
        "/conditions",
        "/conditions/graph",
        "/conditions/graph/spec",
        "/conditions/runtimePlan",
        "/conditions/runtimePlan/plan",
        "/conditions/activeMemory",
        "/conditions/nodes/worker",
        "/host",
        "/host/operatingSystem",
        "/delivery",
        "/time",
        "/cost",
        "/nodes/0",
        "/nodes/1",
        "/nodes/1/time",
        "/nodes/1/cost",
        "/nodes/2",
    ] {
        let mut sample = broken_down();
        let object = sample.pointer_mut(place).assert_value();
        object["surprise"] = json!(1);
        let error = serde_json::from_value::<Sample>(sample)
            .assert_error()
            .to_string();
        assert!(error.contains("surprise"), "{place}: {error}");
    }
}

#[test]
fn incomplete_starting_conditions_are_rejected() {
    for (place, field) in [
        ("/conditions", "delivery"),
        ("/conditions", "runtimePlan"),
        ("/conditions/runtimePlan", "digest"),
        ("/host", "operatingSystem"),
    ] {
        let mut sample = document();
        let object = sample.pointer_mut(place).assert_value();
        object.as_object_mut().assert_value().remove(field);
        let error = serde_json::from_value::<Sample>(sample)
            .assert_error()
            .to_string();
        assert!(error.contains(field), "{place}: {error}");
    }
}

#[test]
fn what_was_delivered_does_not_change_the_fingerprint() {
    let requested: Sample = serde_json::from_value(document()).assert_value();
    let mut delivered = document();
    delivered["delivery"] = json!({
        "remoteBranch": "zeroshot-bench/fix/1",
        "pullRequest": "https://forge.example/acme/widgets/pull/7",
        "timeMs": 4200,
    });
    let delivered: Sample = serde_json::from_value(delivered).assert_value();
    assert_ne!(delivered.delivery, requested.delivery);
    let [delivered, requested] = [delivered, requested].map(|sample| {
        let conditions = sample.conditions.assert_value();
        conditions.fingerprint().assert_value()
    });
    assert_eq!(delivered, requested);
}

#[test]
fn a_record_replaces_nothing_and_leaves_no_temporary_file() {
    let state = openengine_cluster_testkit::TemporaryDirectory::for_test("bench-sample");
    let mut sample: Sample = serde_json::from_value(document()).assert_value();
    let folder = SampleFolder::create(state.as_path(), "fix", &sample.id).assert_value();
    folder.store(&mut sample).assert_value();
    assert_eq!(files(&folder), [RECORD, LOCK]);
    let stored = std::fs::read(folder.path().join(RECORD)).assert_value();
    let stored: Value = serde_json::from_slice(&stored).assert_value();
    assert_eq!(stored, document());
}

fn files(folder: &SampleFolder) -> Vec<String> {
    let mut files: Vec<_> = std::fs::read_dir(folder.path())
        .assert_value()
        .map(|entry| {
            entry
                .assert_value()
                .file_name()
                .into_string()
                .assert_value()
        })
        .collect();
    files.sort();
    files
}

/// A folder that holds `record` as another version of Zeroshot stored it.
fn folder_with(state: &Path, record: &Value) -> SampleFolder {
    let folder = SampleFolder::create(state, "fix", record["id"].as_str().assert_value());
    let folder = folder.assert_value();
    std::fs::write(folder.path().join(RECORD), record.to_string()).assert_value();
    folder
}

fn grading(exit_code: i32) -> Grading {
    serde_json::from_value(json!({
        "id": uuid::Uuid::now_v7().to_string(),
        "startedAt": 1_798_239_426_902_u64,
        "kind": "check",
        "conditions": {"zeroshotVersion": "1.2.3", "target": "local", "command": ["npm", "test"]},
        "fingerprint": "e".repeat(64),
        "host": document()["host"],
        "wallTimeMs": 12,
        "tokenUsage": null,
        "result": {"status": "failed", "exitCode": exit_code},
    }))
    .assert_value()
}

#[test]
fn a_grading_changes_nothing_else_in_an_older_record() {
    let state = openengine_cluster_testkit::TemporaryDirectory::for_test("bench-sample");
    // Reading them as a sample loses the delivery-only conditions and adds the missing fields.
    let mut old = document();
    old["conditions"] = json!({"delivery": "pushed"});
    for field in ["host", "fingerprint", "loopIterations", "nodes", "time"] {
        old.as_object_mut().assert_value().remove(field);
    }
    let folder = folder_with(state.as_path(), &old);
    let gradings = [grading(1), grading(2)];
    let mut expected = old;
    expected["gradings"] = json!([]);
    for grading in &gradings {
        let answer = folder.append(grading).assert_value();
        let stored = serde_json::to_value(grading).assert_value();
        expected["gradings"]
            .as_array_mut()
            .assert_value()
            .push(stored);
        assert_eq!(answer, expected);
        assert_eq!(folder.read().assert_value().0, expected);
    }
    assert_eq!(folder.read().assert_value().1.gradings, gradings);
}

#[test]
fn a_file_that_a_killed_command_left_does_not_block_a_grading() {
    let state = openengine_cluster_testkit::TemporaryDirectory::for_test("bench-sample");
    let folder = folder_with(state.as_path(), &document());
    // The fixed name is the one of earlier versions.
    let left = [
        format!("{RECORD}.tmp"),
        format!("{RECORD}.{}.tmp", uuid::Uuid::now_v7()),
    ];
    for name in &left {
        std::fs::write(folder.path().join(name), "{").assert_value();
    }
    folder.append(&grading(1)).assert_value();
    assert_eq!(folder.read().assert_value().1.gradings.len(), 1);
    assert!(
        folder.read().assert_value().1.gradings[0]
            .result
            .problem()
            .is_none()
    );
}

#[test]
fn storing_the_delivery_keeps_a_grading_that_came_in_between() {
    let state = openengine_cluster_testkit::TemporaryDirectory::for_test("bench-sample");
    let mut sample: Sample = serde_json::from_value(document()).assert_value();
    let folder = SampleFolder::create(state.as_path(), "fix", &sample.id).assert_value();
    folder.store(&mut sample).assert_value();
    folder.append(&grading(1)).assert_value();
    sample.delivery.time_ms = 4200;
    folder.store(&mut sample).assert_value();
    let stored = folder.read().assert_value().1;
    assert_eq!((stored.delivery.time_ms, stored.gradings.len()), (4200, 1));
    assert_eq!(sample, stored);
}

#[test]
fn gradings_from_several_threads_all_survive() {
    let state = openengine_cluster_testkit::TemporaryDirectory::for_test("bench-sample");
    let folder = folder_with(state.as_path(), &document());
    std::thread::scope(|scope| {
        for thread in 0..4 {
            let folder = &folder;
            scope.spawn(move || {
                for _ in 0..5 {
                    folder.append(&grading(thread)).assert_value();
                }
            });
        }
    });
    assert_eq!(folder.read().assert_value().1.gradings.len(), 20);
}

#[test]
fn a_record_of_a_newer_version_is_left_alone() {
    let state = openengine_cluster_testkit::TemporaryDirectory::for_test("bench-sample");
    let mut newer = document();
    newer["surprise"] = json!(1);
    let folder = folder_with(state.as_path(), &newer);
    let error = folder.append(&grading(1)).assert_error().to_string();
    assert!(
        error.contains("surprise") && error.contains("zeroshot update"),
        "{error}"
    );
    let stored = std::fs::read(folder.path().join(RECORD)).assert_value();
    assert_eq!(
        serde_json::from_slice::<Value>(&stored).assert_value(),
        newer
    );
}

mod totals {
    use openengine_cluster_protocol::TokenUsage;

    use super::*;
    use crate::full_v1_reducer::LoopRounds;
    use crate::native_v2_observability::history::breakdown::{
        CostSum, ExecutableBreakdown, NodeBreakdown, RunBreakdown, TimeSplit,
    };

    fn name(name: &str) -> openengine_cluster_protocol::NodeName {
        openengine_cluster_protocol::NodeName::new(name).assert_value()
    }

    fn step(node: &str, time: [Option<u64>; 4], cost: CostSum) -> NodeBreakdown {
        let [total_ms, agent_ms, tool_ms, waiting_ms] = time;
        NodeBreakdown::Executable(ExecutableBreakdown {
            node: name(node),
            is_verifier: false,
            executions: 2,
            attempt_retries: 1,
            time: TimeSplit {
                total_ms,
                agent_ms,
                tool_ms,
                waiting_ms,
            },
            token_usage: None,
            cost,
            resolved_models: None,
        })
    }

    fn review(rounds: Option<LoopRounds>) -> NodeBreakdown {
        NodeBreakdown::Loop {
            node: name("review"),
            rounds,
        }
    }

    fn stated(nano_usd: u64) -> CostSum {
        CostSum {
            nano_usd: Some(nano_usd),
            incomplete: false,
        }
    }

    fn measured(nodes: Vec<NodeBreakdown>, busy_ms: Option<u64>) -> Value {
        let measured = Measured::new(Some(RunBreakdown { nodes, busy_ms }), 1_000);
        json!({
            "retries": measured.retries,
            "loopIterations": measured.loop_iterations,
            "executions": measured.executions,
            "attemptRetries": measured.attempt_retries,
            "time": measured.time,
            "cost": measured.cost,
        })
    }

    #[test]
    fn totals_add_up_and_costs_stay_exact() {
        let three_rounds = LoopRounds {
            visits: 1,
            rounds: 3,
        };
        let known = [Some(500), Some(300), Some(150), Some(50)];
        let nodes = vec![
            review(Some(three_rounds)),
            step("left", known, stated(100_000_000)),
            step("right", known, stated(200_000_000)),
        ];
        // The two steps ran side by side for a part of their time.
        assert_eq!(
            measured(nodes, Some(700)),
            json!({
                "retries": 2, "loopIterations": 3, "executions": 4, "attemptRetries": 2,
                "time": {"totalMs": 1_000, "agentMs": 600, "toolMs": 300, "waitingMs": 100,
                    "outsideNodesMs": 300},
                "cost": {"usd": 0.3, "complete": true},
            })
        );
    }

    #[test]
    fn a_value_unknown_for_one_node_is_unknown_for_the_run() {
        let nodes = vec![
            review(None),
            step("known", [Some(5), Some(3), Some(1), Some(1)], stated(7)),
            step(
                "unknown",
                [Some(5), None, None, Some(1)],
                CostSum {
                    nano_usd: None,
                    incomplete: true,
                },
            ),
        ];
        assert_eq!(
            measured(nodes, None),
            json!({
                "retries": null, "loopIterations": null, "executions": 4, "attemptRetries": 2,
                "time": {"totalMs": 10, "agentMs": null, "toolMs": null, "waitingMs": 2,
                    "outsideNodesMs": null},
                "cost": {"usd": 0.000000007, "complete": false},
            })
        );
        // Stopping a lost run can end its last execution after the measured wall time.
        let late = measured(Vec::new(), Some(1_001));
        assert_eq!(late["time"]["outsideNodesMs"], 0);
        assert_eq!(late["cost"], Value::Null);
        assert_eq!(Measured::new(None, 1_000), Measured::default());
    }

    fn usage(tokens: u64, complete: bool) -> Option<TokenUsage> {
        let usage = json!({"inputTokens": tokens, "outputTokens": 1, "complete": complete});
        Some(serde_json::from_value(usage).assert_value())
    }

    #[test]
    fn the_total_usage_is_complete_only_if_that_of_every_node_is() {
        let breakdown = |usages: [Option<TokenUsage>; 2]| RunBreakdown {
            nodes: usages
                .into_iter()
                .map(|usage| {
                    let mut node = step("node", [Some(0); 4], CostSum::default());
                    if let NodeBreakdown::Executable(node) = &mut node {
                        node.token_usage = usage;
                    }
                    node
                })
                .collect(),
            busy_ms: Some(0),
        };
        let total = |reported, nodes| total_usage(reported, Some(&breakdown(nodes)));
        let known = usage(5, true);
        // A node without usage of its own takes nothing away from the total.
        assert_eq!(total(known.clone(), [known.clone(), None]), known);
        let lost = [known.clone(), usage(0, false)];
        assert_eq!(total(known.clone(), lost.clone()), usage(5, false));
        assert!(!total(None, lost).assert_value().complete);
        assert_eq!(total_usage(known.clone(), None), known);
    }
}

mod listed {
    use super::*;
    use crate::native_v2_cli::bench::test_support::samples::id;

    fn store(state: &Path, number: u64, started_at: u64) {
        let mut record = document();
        record["id"] = json!(id(number));
        record["startedAt"] = json!(started_at);
        folder_with(state, &record);
    }

    #[test]
    fn samples_are_sorted_and_everything_else_is_ignored_or_named() {
        let state = openengine_cluster_testkit::TemporaryDirectory::for_test("bench-sample");
        let state = state.as_path();
        let none = StoredSamples::read(state, "fix").assert_value();
        assert!(none.samples.is_empty() && none.unreadable.is_empty());
        assert!(!state.join(FOLDER).exists());

        for (number, started_at) in [(4, 2), (2, 3), (3, 2), (1, 9)] {
            store(state, number, started_at);
        }
        let folder = state.join(FOLDER).join("fix");
        std::fs::create_dir(folder.join("interrupted")).assert_value();
        std::fs::write(folder.join("notes.txt"), "no sample").assert_value();
        let mut newer = document();
        newer["surprise"] = json!(1);
        folder_with(state, &newer);
        std::fs::create_dir(folder.join("a")).assert_value();
        std::fs::write(folder.join("a").join(RECORD), "{").assert_value();

        let stored = StoredSamples::read(state, "fix").assert_value();
        let ids: Vec<_> = stored
            .samples
            .iter()
            .map(|stored| stored.sample.id.clone())
            .collect();
        assert_eq!(ids, [id(3), id(4), id(2), id(1)]);
        assert_eq!(stored.samples[0].path, folder.join(id(3)));
        let unreadable = json!(stored.unreadable);
        let newer_path = folder.join(newer["id"].as_str().assert_value());
        assert_eq!(unreadable[0]["path"], json!(newer_path));
        assert_eq!(unreadable[1]["path"], json!(folder.join("a")));
        for (index, problem) in [(0, "zeroshot update"), (1, "not valid JSON")] {
            let text = unreadable[index]["problem"].as_str().assert_value();
            assert!(text.contains(problem), "{text}");
        }
    }
}
