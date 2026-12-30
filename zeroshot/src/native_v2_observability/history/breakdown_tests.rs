//! Breakdowns of recorded runs: times come from a settable ledger clock.
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};

use openengine_cluster_protocol::{
    IdempotencyKey, PositiveInteger, Sha256Digest, WorkerErrorCode, WorkerOutcome,
};
use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::{Value, json};

use super::*;
use crate::full_v1_reducer::{ExecutionVoidReason, NodeInstanceId, StructuralOccurrence};
use crate::native_v2_candidate::test_support::{full_graph, success_node};
use crate::native_v2_contract::{ExecutionRef, NodeCompletion, TokenUsageDelta};
use crate::native_v2_supervisor::logging::{lost_accounting_events, terminal_failure_events};
use crate::v2_run_ledger::fake::FakeRunLedger;
use crate::v2_run_ledger::{CreateRun, LedgerClock, SafeLogLine, SafeLogStream};

const RUN: &str = "0199f33f-3b44-7d21-9000-000000000051";

/// A recorded run whose ledger clock the test sets.
struct Recording {
    ledger: FakeRunLedger,
    now: Arc<AtomicU64>,
    run: RunId,
    /// The first execution of each occurrence. Its later visits and attempts share the instance.
    instances: Mutex<BTreeMap<StructuralOccurrence, u64>>,
    occurrences: Mutex<BTreeMap<u64, StructuralOccurrence>>,
}

fn agent() -> Value {
    json!({"kind": "agent", "model": "gpt-5.6"})
}

fn script() -> Value {
    json!({"kind": "script", "command": ["true"]})
}

fn step(name: &str) -> Value {
    json!({"kind": "step", "name": name, "worker": format!("agent.{name}@1"),
        "instructions": "Work.", "input": {"kind": "null"}, "output": {"kind": "null"},
        "inputBindings": [], "writeBindings": [], "timeoutMs": 1000, "attempts": 3})
}

fn check(name: &str) -> Value {
    let mut node = step(name);
    node["kind"] = json!("verifier");
    node["signals"] = json!({"done": ["yes", "no"]});
    node["diagnostic"] = json!({"kind": "null"});
    node
}

impl Recording {
    async fn new(children: Vec<Value>, bindings: &[(&str, Value)]) -> Self {
        let now = Arc::new(AtomicU64::new(1_000));
        let reading = now.clone();
        let clock: LedgerClock = Arc::new(move || {
            UnixTimestampMillis::new(reading.load(Ordering::SeqCst)).assert_value()
        });
        let ledger = FakeRunLedger::new().with_wall_clock(clock);
        let mut admitted = crate::native_v2_runner::test_support::admitted();
        admitted.graph.root = full_graph(children).root;
        *admitted.runtime.nodes_mut() = bindings
            .iter()
            .map(|(name, binding)| {
                let binding = serde_json::from_value(binding.clone()).assert_value_with(name);
                (NodeName::new(*name).assert_value(), binding)
            })
            .collect();
        let run = RunId::new(RUN);
        ledger
            .create_or_get(CreateRun {
                run_id: run.clone(),
                submission_key: IdempotencyKey::new("breakdown").assert_value(),
                submission_digest: Sha256Digest::new("a".repeat(64)).assert_value(),
                admitted,
            })
            .await
            .assert_value();
        let recording = Self {
            ledger,
            now,
            run,
            instances: Mutex::default(),
            occurrences: Mutex::default(),
        };
        recording.append(RunEvent::RunStarted).await;
        recording
    }

    async fn append(&self, event: RunEvent) {
        self.ledger
            .append(&self.run, vec![event])
            .await
            .assert_value();
    }

    fn at(&self, milliseconds: u64) -> &Self {
        self.now.store(milliseconds, Ordering::SeqCst);
        self
    }

    fn reference(&self, id: u64, node: &str) -> ExecutionRef {
        let occurrences = self.occurrences.lock().assert_value();
        let instances = self.instances.lock().assert_value();
        let instance = occurrences
            .get(&id)
            .and_then(|occurrence| instances.get(occurrence));
        ExecutionRef {
            origin_run_id: None,
            public_run_id: None,
            run_id: self.run.clone(),
            node: NodeName::new(node).assert_value(),
            node_instance: NodeInstanceId::new(*instance.assert_value()).assert_value(),
            execution: execution(id),
        }
    }

    async fn start(&self, id: u64, node: &str) {
        self.start_as(id, node, (1, &[])).await;
    }

    async fn start_as(&self, id: u64, node: &str, visit: (u64, &[u64])) {
        let (attempt, map_indices) = visit;
        let occurrence = StructuralOccurrence {
            node: NodeName::new(node).assert_value(),
            map_indices: map_indices.to_vec(),
        };
        self.occurrences
            .lock()
            .assert_value()
            .insert(id, occurrence.clone());
        self.instances
            .lock()
            .assert_value()
            .entry(occurrence.clone())
            .or_insert(id);
        self.append(RunEvent::NodeStarted {
            reference: self.reference(id, node),
            occurrence,
            attempt: PositiveInteger::new(attempt).assert_value(),
            input: Value::Null,
        })
        .await;
    }

    async fn measure(&self, id: u64, measurement: Option<InvocationMeasurement>) {
        self.append(RunEvent::InvocationMeasured {
            execution: execution(id),
            measurement,
        })
        .await;
    }

    async fn usage(&self, id: u64, tokens: Option<u64>) {
        let count = |value: u64| openengine_cluster_protocol::TokenCount::new(value).assert_value();
        self.append(RunEvent::TokenUsageObserved {
            execution: execution(id),
            usage: tokens.map(|tokens| TokenUsageDelta {
                input_tokens: count(tokens),
                output_tokens: count(1),
                cache_read_input_tokens: None,
                cache_creation_input_tokens: None,
            }),
        })
        .await;
    }

    async fn complete(&self, id: u64, node: &str) {
        let outcome = WorkerOutcome::Verified {
            output: Value::Null,
            artifacts: Vec::new(),
        };
        self.settle(id, node, outcome).await;
    }

    async fn verdict(&self, id: u64, node: &str, done: &str) {
        let outcome = json!({"status": "verifier", "output": null, "signals": {"done": done},
            "diagnostic": null, "artifacts": []});
        let outcome = serde_json::from_value(outcome).assert_value();
        self.settle(id, node, outcome).await;
    }

    async fn settle(&self, id: u64, node: &str, outcome: WorkerOutcome) {
        self.append(RunEvent::NodeCompleted {
            completion: NodeCompletion {
                reference: self.reference(id, node),
                outcome,
            },
        })
        .await;
    }

    async fn stored(&self) -> StoredRun {
        let stored = self.ledger.get(&self.run).await;
        stored.assert_value().assert_value()
    }

    /// Ends the run as a new controller does after the previous one died.
    async fn lose(&self) {
        let stored = self.stored().await;
        let mut events = lost_accounting_events(&stored);
        let crash = WorkerOutcome::declared_failure(WorkerErrorCode::Crash);
        let terminal = terminal_failure_events(&stored.snapshot, "runtime_lost", crash);
        events.extend(terminal.assert_value());
        let appended = self.ledger.append(&self.run, events).await;
        appended.assert_value();
    }

    async fn breakdown(&self) -> RunBreakdown {
        run_breakdown(&self.ledger, &self.run).await.assert_value()
    }
}

fn execution(id: u64) -> ExecutionId {
    ExecutionId::new(id).assert_value()
}

fn measured(duration_ms: u64, tool_ms: Option<u64>, cost: Option<u64>) -> InvocationMeasurement {
    InvocationMeasurement {
        duration_ms,
        tool_ms,
        cost_nano_usd: cost,
        models: None,
    }
}

/// An invocation whose harness named these models for the responses to the node's own agent.
fn answered_by(names: &[&str]) -> Option<InvocationMeasurement> {
    Some(InvocationMeasurement {
        models: Some(models(names)),
        ..measured(1, Some(0), Some(1))
    })
}

fn models(names: &[&str]) -> BTreeSet<ModelId> {
    let model = |name: &&str| ModelId::new(*name).assert_value();
    names.iter().map(model).collect()
}

fn executable<'a>(breakdown: &'a RunBreakdown, name: &str) -> &'a ExecutableBreakdown {
    breakdown
        .nodes
        .iter()
        .find_map(|node| match node {
            NodeBreakdown::Executable(node) if node.node.as_str() == name => Some(node),
            _ => None,
        })
        .assert_value_with(name)
}

fn rounds(breakdown: &RunBreakdown) -> Vec<(&str, Option<LoopRounds>)> {
    let nodes = breakdown.nodes.iter();
    nodes
        .filter_map(|node| match node {
            NodeBreakdown::Loop { node, rounds } => Some((node.as_str(), *rounds)),
            NodeBreakdown::Executable(_) => None,
        })
        .collect()
}

/// Total, agent, tool and waiting time.
fn times(split: TimeSplit) -> [Option<u64>; 4] {
    [
        split.total_ms,
        split.agent_ms,
        split.tool_ms,
        split.waiting_ms,
    ]
}

#[tokio::test]
async fn invocations_split_an_agent_node_and_every_node_is_listed() {
    let run = Recording::new(
        vec![step("work"), step("never"), success_node()],
        &[("work", agent()), ("never", agent())],
    )
    .await;
    run.at(1_000).start(1, "work").await;
    // Two invocations, as after a corrected answer.
    run.measure(1, Some(measured(300, Some(100), Some(5))))
        .await;
    run.measure(1, Some(measured(200, Some(0), Some(7)))).await;
    run.usage(1, Some(10)).await;
    run.usage(1, Some(20)).await;
    run.at(1_600)
        .settle(
            1,
            "work",
            WorkerOutcome::declared_failure(WorkerErrorCode::Crash),
        )
        .await;
    run.at(2_000).start_as(2, "work", (2, &[])).await;
    run.measure(2, Some(measured(90, Some(50), Some(1)))).await;
    run.usage(2, Some(5)).await;
    run.at(2_100).complete(2, "work").await;

    let breakdown = run.breakdown().await;

    let work = executable(&breakdown, "work");
    assert_eq!((work.executions, work.attempt_retries), (2, 1));
    let expected = [Some(700), Some(440), Some(150), Some(110)];
    assert_eq!(times(work.time), expected);
    let usage = work.token_usage.as_ref().assert_value();
    assert_eq!(
        (usage.input_tokens.get(), usage.output_tokens.get()),
        (35, 3)
    );
    assert!(usage.complete);
    assert_eq!(
        work.cost,
        CostSum {
            nano_usd: Some(13),
            incomplete: false
        }
    );
    assert_eq!(
        executable(&breakdown, "never"),
        &ExecutableBreakdown::unreached(&NodeName::new("never").assert_value(), false)
    );
    assert_eq!(breakdown.nodes.len(), 2);
    assert_eq!(breakdown.busy_ms, Some(700));
}

#[tokio::test]
async fn every_kind_of_binding_has_its_own_split() {
    let decision = json!({"kind": "decision", "api": "systemone", "model": "jev-1.14.0",
        "minProbability": 0.8, "uncertainLabel": "no", "connections": {}});
    let names = ["script", "ask", "decide"];
    let mut children: Vec<_> = names.iter().map(|name| check(name)).collect();
    children.push(success_node());
    let run = Recording::new(
        children,
        &[
            ("script", script()),
            ("ask", json!({"kind": "request"})),
            ("decide", decision),
        ],
    )
    .await;
    for (id, name) in (1..).zip(names) {
        run.at(id * 1_000).start(id, name).await;
        if name == "decide" {
            run.usage(id, Some(4)).await;
        }
        run.at(id * 1_000 + 40).verdict(id, name, "yes").await;
    }

    let breakdown = run.breakdown().await;

    let split = |name| times(executable(&breakdown, name).time);
    assert_eq!(split("script"), [Some(40), Some(0), Some(40), Some(0)]);
    assert_eq!(split("ask"), [Some(40), Some(0), Some(0), Some(40)]);
    assert_eq!(split("decide"), [Some(40), Some(40), Some(0), Some(0)]);
    // A script needs no model; the decision's model call has a price that nobody states.
    assert_eq!(executable(&breakdown, "script").cost, CostSum::default());
    assert_eq!(executable(&breakdown, "decide").cost, CostSum::UNSTATED);
}

#[tokio::test]
async fn unknown_parts_never_become_zero() {
    let names = ["untimed", "lost", "unmeasured"];
    let mut children: Vec<_> = names.iter().map(|name| step(name)).collect();
    children.push(success_node());
    let run = Recording::new(children, &names.map(|name| (name, agent()))).await;
    for (id, name) in (1..).zip(names) {
        run.at(id * 1_000).start(id, name).await;
        match name {
            "untimed" => {
                run.measure(id, Some(measured(10, Some(5), Some(3)))).await;
                run.measure(id, Some(measured(20, None, None))).await;
            }
            "lost" => {
                run.measure(id, Some(measured(10, Some(5), None))).await;
                run.measure(id, None).await;
            }
            // As in a ledger from before measurements existed.
            _ => run.usage(id, None).await,
        }
        run.at(id * 1_000 + 100).complete(id, name).await;
    }

    let breakdown = run.breakdown().await;

    let split = |name| times(executable(&breakdown, name).time);
    assert_eq!(split("untimed"), [Some(100), None, None, Some(70)]);
    assert_eq!(split("lost"), [Some(100), None, None, None]);
    assert_eq!(split("unmeasured"), [Some(100), None, None, None]);
    let partial = executable(&breakdown, "untimed").cost;
    assert_eq!((partial.nano_usd, partial.incomplete), (Some(3), true));
    assert_eq!(executable(&breakdown, "lost").cost, CostSum::UNSTATED);
    assert_eq!(executable(&breakdown, "unmeasured").cost, CostSum::UNSTATED);
    let usage = executable(&breakdown, "unmeasured").token_usage.as_ref();
    assert!(!usage.assert_value().complete);
}

#[tokio::test]
async fn a_lost_controller_leaves_the_accounting_of_open_agents_unknown() {
    let both = json!({"kind": "par", "name": "both", "state": {"kind": "null"},
        "branches": [step("agent"), step("script")], "join": {"kind": "all"},
        "promotedStatePaths": []});
    let run = Recording::new(
        vec![both, success_node()],
        &[("agent", agent()), ("script", script())],
    )
    .await;
    run.at(1_000).start(1, "agent").await;
    run.start(2, "script").await;
    run.measure(1, Some(measured(300, Some(100), Some(5))))
        .await;
    run.usage(1, Some(10)).await;
    // The second invocation of the agent and the script were running.
    run.at(2_000).lose().await;

    let breakdown = run.breakdown().await;

    let lost = executable(&breakdown, "agent");
    assert_eq!(times(lost.time), [Some(1_000), None, None, None]);
    let partial = CostSum {
        nano_usd: Some(5),
        incomplete: true,
    };
    assert_eq!(lost.cost, partial);
    let usage = lost.token_usage.as_ref().assert_value();
    assert_eq!((usage.input_tokens.get(), usage.complete), (10, false));
    let script = executable(&breakdown, "script");
    assert_eq!(
        times(script.time),
        [Some(1_000), Some(0), Some(1_000), Some(0)]
    );
    assert_eq!(script.token_usage, None);
    assert_eq!(script.cost, CostSum::default());
}

#[tokio::test]
async fn a_lost_decision_loses_only_its_usage() {
    let decision = json!({"kind": "decision", "api": "systemone", "model": "jev-1.14.0",
        "minProbability": 0.8, "uncertainLabel": "no", "connections": {}});
    let run = Recording::new(
        vec![check("decide"), success_node()],
        &[("decide", decision)],
    )
    .await;
    run.at(1_000).start(1, "decide").await;
    let events = lost_accounting_events(&run.stored().await);
    assert!(matches!(
        events[..],
        [RunEvent::TokenUsageObserved { usage: None, .. }]
    ));
    run.at(1_040).lose().await;
    let breakdown = run.breakdown().await;
    let decide = executable(&breakdown, "decide");
    assert_eq!(times(decide.time), [Some(40), Some(40), Some(0), Some(0)]);
    assert_eq!(decide.cost, CostSum::UNSTATED);
    assert!(!decide.token_usage.as_ref().assert_value().complete);
}

#[tokio::test]
async fn an_execution_without_usage_makes_that_of_its_agent_incomplete() {
    let run = Recording::new(vec![step("work"), success_node()], &[("work", agent())]).await;
    run.start(1, "work").await;
    run.measure(1, Some(measured(1, Some(0), None))).await;
    run.usage(1, Some(10)).await;
    let crash = WorkerOutcome::declared_failure(WorkerErrorCode::Crash);
    run.settle(1, "work", crash).await;
    // As in a ledger from before a lost controller recorded what it lost.
    run.start_as(2, "work", (2, &[])).await;
    run.complete(2, "work").await;
    let breakdown = run.breakdown().await;
    let usage = executable(&breakdown, "work").token_usage.as_ref();
    let usage = usage.assert_value();
    assert_eq!((usage.input_tokens.get(), usage.complete), (10, false));
}

#[tokio::test]
async fn a_harness_that_could_not_be_started_is_no_model_work() {
    let run = Recording::new(
        vec![step("recovered"), step("refused"), success_node()],
        &[("recovered", agent()), ("refused", agent())],
    )
    .await;
    let not_started = Some(InvocationMeasurement::NOT_STARTED);
    let crash = WorkerOutcome::declared_failure(WorkerErrorCode::Crash);
    run.at(1_000).start(1, "recovered").await;
    run.measure(1, not_started.clone()).await;
    run.at(1_010).settle(1, "recovered", crash.clone()).await;
    run.at(1_020).start_as(2, "recovered", (2, &[])).await;
    run.measure(2, Some(measured(90, Some(30), Some(7)))).await;
    run.usage(2, Some(10)).await;
    run.at(1_120).complete(2, "recovered").await;
    run.at(2_000).start(3, "refused").await;
    run.measure(3, not_started.clone()).await;
    run.measure(3, not_started).await;
    run.at(2_050).settle(3, "refused", crash).await;

    let breakdown = run.breakdown().await;

    let recovered = executable(&breakdown, "recovered");
    let expected = [Some(110), Some(60), Some(30), Some(20)];
    assert_eq!(times(recovered.time), expected);
    let stated = CostSum {
        nano_usd: Some(7),
        incomplete: false,
    };
    assert_eq!(recovered.cost, stated);
    assert!(recovered.token_usage.as_ref().assert_value().complete);
    let refused = executable(&breakdown, "refused");
    assert_eq!(times(refused.time), [Some(50), Some(0), Some(0), Some(50)]);
    assert_eq!(refused.cost, CostSum::default());
    assert_eq!(refused.token_usage, None);
}

#[tokio::test]
async fn the_models_of_a_node_are_those_of_all_its_executions() {
    for order in [["opus-a", "opus-b"], ["opus-b", "opus-a"]] {
        let run = Recording::new(
            vec![step("work"), step("never"), step("script"), success_node()],
            &[("work", agent()), ("never", agent()), ("script", script())],
        )
        .await;
        for (id, model) in (1..).zip(order) {
            run.start_as(id, "work", (id, &[])).await;
            run.measure(id, answered_by(&[model])).await;
            // The first process ended before its model answered, a correction needed another one.
            run.measure(id, answered_by(&[])).await;
            let crash = WorkerOutcome::declared_failure(WorkerErrorCode::Crash);
            run.settle(id, "work", crash).await;
        }
        run.start(3, "script").await;
        run.complete(3, "script").await;

        let breakdown = run.breakdown().await;

        let resolved = |name| executable(&breakdown, name).resolved_models.clone();
        assert_eq!(resolved("work"), Some(models(&["opus-a", "opus-b"])));
        assert_eq!(resolved("never"), None);
        assert_eq!(resolved("script"), None);
    }
}

#[tokio::test]
async fn one_invocation_without_its_models_leaves_those_of_the_node_unknown() {
    let known = || answered_by(&["opus-a"]);
    let silent = Some(measured(5, Some(0), None));
    let not_started = Some(InvocationMeasurement::NOT_STARTED);
    for (case, first, second, expected) in [
        ("lost", vec![known()], vec![None], None),
        ("not reported", vec![known(), silent], vec![known()], None),
        ("no measurement", vec![known()], vec![], None),
        ("no response", vec![answered_by(&[])], vec![], None),
        (
            "no harness",
            vec![not_started.clone()],
            vec![not_started.clone(), known()],
            Some(models(&["opus-a"])),
        ),
        (
            "never a harness",
            vec![not_started.clone()],
            vec![not_started],
            None,
        ),
    ] {
        let run = Recording::new(vec![step("work"), success_node()], &[("work", agent())]).await;
        for (id, measurements) in (1..).zip([first, second]) {
            run.start_as(id, "work", (id, &[])).await;
            for measurement in measurements {
                run.measure(id, measurement).await;
            }
            let crash = WorkerOutcome::declared_failure(WorkerErrorCode::Crash);
            run.settle(id, "work", crash).await;
        }
        let breakdown = run.breakdown().await;
        let work = executable(&breakdown, "work");
        assert_eq!(work.resolved_models, expected, "{case}");
    }
}

/// A stop at 1,600 ms to wait and a force-stop of the waiting run at 1,700 ms.
async fn wait_and_stop(run: &Recording) {
    let suspension = json!({"reason": "wait", "node": "pause", "createdAt": 1_000,
        "wait": {"dueAt": 9_000}});
    let suspension = serde_json::from_value(suspension).assert_value();
    run.at(1_600)
        .append(RunEvent::Suspended { suspension })
        .await;
    run.at(1_700).append(RunEvent::ForceStopRequested).await;
    let snapshot = run.stored().await.snapshot;
    let events = terminal_failure_events(&snapshot, "force_stopped", WorkerOutcome::stopped());
    let appended = run.ledger.append(&run.run, events.assert_value());
    appended.await.assert_value();
}

#[tokio::test]
async fn a_held_execution_waits_until_the_run_stops_waiting() {
    let both = json!({"kind": "par", "name": "both", "state": {"kind": "null"},
        "branches": [check("ask"), step("pause"), step("work")], "join": {"kind": "all"},
        "promotedStatePaths": []});
    let request = json!({"kind": "request"});
    let run = Recording::new(
        vec![both, success_node()],
        &[
            ("ask", request.clone()),
            ("pause", request),
            ("work", script()),
        ],
    )
    .await;
    run.at(1_000).start(1, "ask").await;
    let reference = run.reference(1, "ask");
    run.append(RunEvent::RequestDeferred { reference }).await;
    run.start(2, "pause").await;
    let reference = run.reference(2, "pause");
    run.append(RunEvent::WaitDeferred { reference }).await;
    // The run cannot stop to wait before the other branch is done.
    run.start(3, "work").await;
    run.at(1_500).complete(3, "work").await;
    wait_and_stop(&run).await;

    let breakdown = run.breakdown().await;

    let split = |name| times(executable(&breakdown, name).time);
    let waited = [Some(600), Some(0), Some(0), Some(600)];
    assert_eq!((split("ask"), split("pause")), (waited, waited));
    assert_eq!(split("work"), [Some(500), Some(0), Some(500), Some(0)]);
    assert_eq!(breakdown.busy_ms, Some(600));
    assert_eq!(executable(&breakdown, "ask").token_usage, None);
}

#[tokio::test]
async fn measurements_are_cut_to_the_time_of_their_execution() {
    let run = Recording::new(vec![step("work"), success_node()], &[("work", agent())]).await;
    run.start(1, "work").await;
    run.measure(1, Some(measured(102, Some(101), None))).await;
    run.at(1_100).complete(1, "work").await;
    let breakdown = run.breakdown().await;
    let expected = [Some(100), Some(0), Some(100), Some(0)];
    assert_eq!(times(executable(&breakdown, "work").time), expected);
}

#[tokio::test]
async fn parallel_nodes_and_map_items_overlap_in_the_busy_time_only() {
    let each = json!({"kind": "map", "name": "each", "state": {"kind": "null"},
        "body": step("item"), "over": {"source": "state", "path": ["items"]}, "maxItems": 2,
        "promotedStatePaths": []});
    let both = json!({"kind": "par", "name": "both", "state": {"kind": "null"},
        "branches": [step("left"), step("right")], "join": {"kind": "any"},
        "promotedStatePaths": []});
    let run = Recording::new(
        vec![both, each, success_node()],
        &["left", "right", "item"].map(|name| (name, script())),
    )
    .await;
    run.at(1_000).start(1, "left").await;
    run.at(1_020).start(2, "right").await;
    run.at(1_050).complete(1, "left").await;
    // The join no longer needs the other branch.
    run.at(1_070)
        .append(RunEvent::ExecutionVoided {
            reference: run.reference(2, "right"),
            reason: ExecutionVoidReason::ParallelJoin,
        })
        .await;
    run.at(2_000).start_as(3, "item", (1, &[0])).await;
    run.start_as(4, "item", (1, &[1])).await;
    run.at(2_010).complete(3, "item").await;
    run.at(2_030).complete(4, "item").await;

    let breakdown = run.breakdown().await;

    let total = |name| executable(&breakdown, name).time.total_ms;
    assert_eq!((total("left"), total("right")), (Some(50), Some(50)));
    assert_eq!(executable(&breakdown, "item").executions, 2);
    assert_eq!(executable(&breakdown, "item").attempt_retries, 0);
    assert_eq!(total("item"), Some(40));
    assert_eq!(breakdown.busy_ms, Some(70 + 30));
}

#[tokio::test]
async fn an_execution_without_an_end_or_a_recorded_time_is_unknown() {
    let run = Recording::new(
        vec![step("open"), step("done"), success_node()],
        &[("open", script()), ("done", script())],
    )
    .await;
    run.start(1, "done").await;
    run.at(1_010).complete(1, "done").await;
    run.start(2, "open").await;
    let breakdown = run.breakdown().await;
    assert_eq!(times(executable(&breakdown, "open").time), [None; 4]);
    assert_eq!(executable(&breakdown, "open").executions, 1);
    assert_eq!(executable(&breakdown, "done").time.total_ms, Some(10));
    assert_eq!(breakdown.busy_ms, None);

    // Events from before ledgers recorded their time.
    let read = read_executions(&run.ledger, &run.run).await;
    let mut executions = read.assert_value().assert_value();
    executions.get_mut(&execution(1)).assert_value().started = None;
    let stored = run.ledger.get(&run.run).await.assert_value();
    let breakdown = break_down(stored.assert_value(), &executions);
    assert_eq!(times(executable(&breakdown, "done").time), [None; 4]);
}

fn review_loop() -> Vec<Value> {
    let done = json!({"kind": "in", "labels": ["yes"],
        "value": {"source": "signal", "name": "check", "field": "done"}});
    vec![
        json!({"kind": "loop", "name": "review", "state": {"kind": "null"}, "maxIterations": 5,
            "promotedStatePaths": [], "until": done,
            "body": {"kind": "seq", "name": "round", "state": {"kind": "null"},
                "children": [step("fix"), check("check")], "promotedStatePaths": []}}),
        success_node(),
    ]
}

#[tokio::test]
async fn loops_list_their_rounds_in_graph_order() {
    let run = Recording::new(review_loop(), &[("fix", script()), ("check", script())]).await;
    assert_eq!(
        rounds(&run.breakdown().await),
        [("review", Some(LoopRounds::default()))]
    );
    for (id, done) in [(1, "no"), (3, "yes")] {
        run.start(id, "fix").await;
        run.complete(id, "fix").await;
        run.start(id + 1, "check").await;
        run.verdict(id + 1, "check", done).await;
    }
    let breakdown = run.breakdown().await;
    let two = LoopRounds {
        visits: 1,
        rounds: 2,
    };
    assert_eq!(rounds(&breakdown), [("review", Some(two))]);
    assert_eq!(two.repeated(), 1);
    assert!(matches!(
        &breakdown.nodes[..],
        [
            NodeBreakdown::Loop { .. },
            NodeBreakdown::Executable(fix),
            NodeBreakdown::Executable(check)
        ] if !fix.is_verifier && check.is_verifier
    ));
}

#[tokio::test]
async fn a_history_that_cannot_be_reduced_leaves_only_the_loops_unknown() {
    let run = Recording::new(review_loop(), &[("fix", script()), ("check", script())]).await;
    // No traversal reaches the check before the fix.
    run.start(1, "check").await;
    run.at(1_010).verdict(1, "check", "yes").await;
    let breakdown = run.breakdown().await;
    assert_eq!(rounds(&breakdown), [("review", None)]);
    assert_eq!(executable(&breakdown, "check").time.total_ms, Some(10));
}

#[tokio::test]
async fn a_ledger_is_read_to_its_end_over_several_pages() {
    let run = Recording::new(vec![step("work"), success_node()], &[("work", script())]).await;
    run.start(1, "work").await;
    for _ in 0..3 {
        let lines = (0..200).map(|_| RunEvent::SafeLog {
            execution: Some(execution(1)),
            timestamp: UnixTimestampMillis::new(1).assert_value(),
            stream: SafeLogStream::Output,
            line: SafeLogLine::new("line").assert_value(),
            diagnostic: None,
        });
        let appended = run.ledger.append(&run.run, lines.collect()).await;
        appended.assert_value();
    }
    run.at(1_010).complete(1, "work").await;
    let breakdown = run.breakdown().await;
    assert_eq!(executable(&breakdown, "work").time.total_ms, Some(10));
    let missing = RunId::new("0199f33f-3b44-7d21-9000-000000000052");
    assert!(run_breakdown(&run.ledger, &missing).await.is_none());
}
