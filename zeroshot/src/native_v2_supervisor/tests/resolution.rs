use super::*;
use openengine_cluster_protocol::{
    RunConnectionRequirements, RunConnectionValues, StaticConnectionValues,
};

#[derive(Clone, Copy)]
enum Reply {
    Ready,
    Fail(ConnectionResolutionError),
    Pending,
}

struct Resolver {
    node: &'static str,
    replies: StdMutex<VecDeque<Reply>>,
    calls: AtomicUsize,
    dropped: AtomicUsize,
}

impl Resolver {
    fn new(node: &'static str, replies: impl IntoIterator<Item = Reply>) -> Arc<Self> {
        Arc::new(Self {
            node,
            replies: StdMutex::new(replies.into_iter().collect()),
            calls: AtomicUsize::new(0),
            dropped: AtomicUsize::new(0),
        })
    }

    async fn wait_for_call(&self) {
        tokio::time::timeout(Duration::from_secs(1), async {
            while self.calls.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .assert_value_with("resolver started");
    }
}

pub(super) struct PendingResolution<'a>(pub(super) &'a AtomicUsize);

impl Drop for PendingResolution<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl RunConnectionResolver for Resolver {
    async fn resolve(
        &self,
        requirements: RunConnectionRequirements,
    ) -> Result<RunConnectionValues, ConnectionResolutionError> {
        if requirements.keys().any(|key| key.as_str() == self.node) {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let reply = self
                .replies
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .pop_front()
                .unwrap_or(Reply::Ready);
            match reply {
                Reply::Ready => {}
                Reply::Fail(error) => return Err(error),
                Reply::Pending => {
                    let _pending = PendingResolution(&self.dropped);
                    return std::future::pending().await;
                }
            }
        }
        requirements
            .into_iter()
            .map(|(key, fields)| {
                let values = fields
                    .into_iter()
                    .map(|field| (field, "private-token".to_owned()))
                    .collect();
                StaticConnectionValues::new(values)
                    .map(|values| (key, values))
                    .map_err(|_| ConnectionResolutionError::InvalidResponse)
            })
            .collect()
    }
}

async fn with_resolver(graph: GraphSpec, resolver: Arc<Resolver>) -> Harness {
    harness_with_options(
        graph,
        Value::Null,
        FakeDriver::default(),
        HarnessOptions {
            max_concurrency: None,
            session_scope: SessionScope::Execution,
            resolver: Some(resolver),
        },
    )
    .await
}

/// The measurements in the ledger for the executions of a node, and how often it has token usage.
pub(super) async fn accounting(
    harness: &Harness,
    node: &str,
) -> (Vec<Option<InvocationMeasurement>>, usize) {
    let tail = harness
        .ledger
        .snapshot_and_tail(&harness.supervisor.run_id, None)
        .await
        .assert_value();
    let of_node = |execution: &ExecutionId| {
        tail.snapshot.executions[execution].reference.node.as_str() == node
    };
    let (mut measurements, mut usages) = (Vec::new(), 0);
    for stored in &tail.events {
        match &stored.event {
            RunEvent::InvocationMeasured {
                execution,
                measurement,
            } if of_node(execution) => measurements.push(measurement.clone()),
            RunEvent::TokenUsageObserved { execution, .. } if of_node(execution) => usages += 1,
            _ => {}
        }
    }
    (measurements, usages)
}

pub(super) async fn assert_no_harness_started(harness: &Harness, node: &str) {
    let not_started = vec![Some(InvocationMeasurement::NOT_STARTED)];
    assert_eq!(accounting(harness, node).await, (not_started, 0), "{node}");
}

pub(super) fn worker_graph(timeout: Option<u64>) -> GraphSpec {
    single_step_graph("worker", timeout)
}

pub(super) fn single_step_graph(name: &str, timeout: Option<u64>) -> GraphSpec {
    let mut worker = step(name, 10_000);
    if name == "script" {
        worker.as_object_mut().assert_value().remove("instructions");
    }
    if let Some(timeout) = timeout {
        worker["timeoutMs"] = json!(timeout);
    } else {
        worker.as_object_mut().assert_value().remove("timeoutMs");
    }
    graph(
        sequence(vec![worker, succeed("done")], null_type()),
        null_type(),
    )
}

#[tokio::test(start_paused = true)]
async fn transient_resolution_recovers_without_consuming_an_execution_attempt() {
    let resolver = Resolver::new(
        "worker",
        [
            Reply::Fail(ConnectionResolutionError::Unavailable),
            Reply::Fail(ConnectionResolutionError::Unavailable),
            Reply::Ready,
        ],
    );
    let harness = with_resolver(worker_graph(None), resolver.clone()).await;
    assert!(matches!(
        harness.supervisor.drive().await.assert_value(),
        TerminalResult::Succeeded { .. }
    ));
    assert_eq!(resolver.calls.load(Ordering::SeqCst), 3);
    assert_eq!(harness.driver.starts("worker"), 1);
    let stored = stored_run(&harness.ledger).await;
    assert_eq!(stored.snapshot.executions.len(), 1);
    assert!(
        stored
            .snapshot
            .executions
            .values()
            .all(|execution| execution.attempt.get() == 1)
    );
    let tail = harness
        .ledger
        .snapshot_and_tail(&stored.snapshot.run_id, None)
        .await
        .assert_value();
    let encoded = serde_json::to_string(&tail.events).assert_value();
    assert!(!encoded.contains("private-token"));
    assert!(encoded.contains("waiting for connection resolution"));
}

async fn unstarted_outcome(harness: &Harness) -> WorkerOutcome {
    assert_eq!(harness.driver.starts("worker"), 0);
    assert_no_harness_started(harness, "worker").await;
    let stored = stored_run(&harness.ledger).await;
    assert_eq!(stored.snapshot.executions.len(), 1);
    stored
        .snapshot
        .executions
        .values()
        .next()
        .assert_value()
        .outcome()
        .assert_value()
        .clone()
}

#[tokio::test(start_paused = true)]
async fn confirmed_refusal_and_invalid_response_are_not_retried() {
    for (error, expected) in [
        (
            ConnectionResolutionError::Refused,
            WorkerOutcome::authentication_refusal(),
        ),
        (
            ConnectionResolutionError::InvalidResponse,
            WorkerOutcome::malformed(),
        ),
    ] {
        let resolver = Resolver::new("worker", [Reply::Fail(error), Reply::Pending]);
        let harness = with_resolver(worker_graph(None), resolver.clone()).await;
        harness.supervisor.drive().await.assert_value();
        assert_eq!(resolver.calls.load(Ordering::SeqCst), 1);
        assert_eq!(unstarted_outcome(&harness).await, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn unavailable_and_stalled_connections_have_a_finite_budget_without_node_timeout() {
    for (reply, calls) in [
        (Reply::Fail(ConnectionResolutionError::Unavailable), 6),
        (Reply::Pending, 1),
    ] {
        let resolver = Resolver::new("worker", [reply; 7]);
        let harness = with_resolver(worker_graph(None), resolver.clone()).await;
        let start = tokio::time::Instant::now();
        let result = harness.supervisor.drive().await.assert_value();
        assert!(matches!(result, TerminalResult::Failed { .. }));
        assert!(start.elapsed() <= Duration::from_secs(301));
        assert_eq!(resolver.calls.load(Ordering::SeqCst), calls);
        assert_eq!(
            unstarted_outcome(&harness).await,
            WorkerOutcome::declared_failure(WorkerErrorCode::Refusal)
        );
    }
}

#[tokio::test(start_paused = true)]
async fn node_deadline_includes_initial_resolution_and_stops_its_future() {
    let resolver = Resolver::new("worker", [Reply::Pending]);
    let harness = with_resolver(worker_graph(Some(20)), resolver.clone()).await;
    harness.supervisor.drive().await.assert_value();
    assert_eq!(resolver.dropped.load(Ordering::SeqCst), 1);
    assert_eq!(
        unstarted_outcome(&harness).await,
        WorkerOutcome::declared_failure(WorkerErrorCode::Timeout)
    );
}

#[tokio::test(start_paused = true)]
async fn a_script_that_never_started_records_no_harness_invocation() {
    let refused = Reply::Fail(ConnectionResolutionError::Refused);
    for reply in [refused, Reply::Pending] {
        let resolver = Resolver::new("script", [reply]);
        let harness = with_resolver(single_step_graph("script", Some(20)), resolver).await;
        harness.supervisor.drive().await.assert_value();
        assert_eq!(harness.driver.starts("script"), 0);
        assert_eq!(accounting(&harness, "script").await, (vec![], 0));
    }
}

/// A worker that runs again in the next loop round when it was refused or timed out.
fn retrying_worker_graph() -> GraphSpec {
    let error = json!({"kind": "in", "value": {"name": "worker", "source": "error"},
        "labels": ["refusal", "timeout"]});
    let retry = json!({"kind": "loop", "name": "retry", "state": null_type(),
        "body": step("worker", 1_000), "maxIterations": 2, "promotedStatePaths": [],
        "until": {"kind": "not", "guard": error}});
    graph(
        sequence(vec![retry, succeed("done")], null_type()),
        null_type(),
    )
}

#[tokio::test(start_paused = true)]
async fn an_execution_that_never_started_keeps_the_accounting_of_its_retry_complete() {
    use crate::native_v2_observability::history::breakdown::{CostSum, NodeBreakdown, run_breakdown};
    let refused = Reply::Fail(ConnectionResolutionError::Refused);
    for reply in [refused, Reply::Pending] {
        let resolver = Resolver::new("worker", [reply, Reply::Ready]);
        let harness = with_resolver(retrying_worker_graph(), resolver).await;
        let measured = InvocationMeasurement {
            duration_ms: 0,
            tool_ms: Some(0),
            cost_nano_usd: Some(7),
            models: None,
        };
        let usage =
            serde_json::from_value(json!({"inputTokens": 7, "outputTokens": 5})).assert_value();
        let retry = VecDeque::from([Behavior::Measured(measured, usage)]);
        harness
            .driver
            .state()
            .scripts
            .insert("worker".to_owned(), retry);
        let terminal = harness.supervisor.drive().await.assert_value();
        assert!(matches!(terminal, TerminalResult::Succeeded { .. }));
        assert_eq!(harness.driver.starts("worker"), 1);

        let run_id = &harness.supervisor.run_id;
        let breakdown = run_breakdown(harness.ledger.as_ref(), run_id).await;
        let breakdown = breakdown.assert_value();
        let mut nodes = breakdown.nodes.iter();
        let worker = nodes.find_map(|node| match node {
            NodeBreakdown::Executable(worker) => Some(worker),
            NodeBreakdown::Loop { .. } => None,
        });
        let worker = worker.assert_value();
        assert_eq!(worker.executions, 2);
        assert!(worker.token_usage.as_ref().assert_value().complete);
        let stored = stored_run(&harness.ledger).await;
        assert_eq!(worker.token_usage, stored.snapshot.token_usage);
        let stated = CostSum {
            nano_usd: Some(7),
            incomplete: false,
        };
        assert_eq!(worker.cost, stated);
    }
}

#[tokio::test]
async fn force_stop_and_runtime_loss_cancel_initial_resolution_without_late_start() {
    for lost in [false, true] {
        let resolver = Resolver::new("worker", [Reply::Pending]);
        let harness = with_resolver(worker_graph(None), resolver.clone()).await;
        let drive = harness.spawn_drive();
        resolver.wait_for_call().await;
        if lost {
            harness.supervisor.runtime_lost().await;
        } else {
            harness.supervisor.force_stop().await.assert_value();
        }
        let terminal = tokio::time::timeout(Duration::from_secs(1), drive)
            .await
            .assert_value()
            .assert_value()
            .assert_value();
        assert_eq!(
            terminal,
            TerminalResult::Failed {
                context: None,
                reason: EnumLabel::new(if lost {
                    "runtime_lost"
                } else {
                    "force_stopped"
                })
                .assert_value(),
            }
        );
        assert_eq!(resolver.dropped.load(Ordering::SeqCst), 1);
        assert_eq!(harness.driver.starts("worker"), 0);
        assert_eq!(harness.sessions.opened.load(Ordering::SeqCst), 0);
        if !lost {
            assert_no_harness_started(&harness, "worker").await;
        }
        assert!(
            stored_run(&harness.ledger)
                .await
                .snapshot
                .active_executions()
                .next()
                .is_none()
        );
    }
}

#[tokio::test]
async fn a_waiting_resolver_does_not_block_a_parallel_winner_or_its_void() {
    let resolver = Resolver::new("slow", [Reply::Pending]);
    let harness = with_resolver(
        parallel(
            json!({"kind": "any"}),
            vec![verifier("slow", 10_000), verifier("fast", 10_000)],
        ),
        resolver.clone(),
    )
    .await;
    assert_parallel_winner(&harness).await;
    assert_eq!(resolver.calls.load(Ordering::SeqCst), 1);
    assert_eq!(resolver.dropped.load(Ordering::SeqCst), 1);
}

pub(super) async fn assert_parallel_winner(harness: &Harness) {
    let terminal = tokio::time::timeout(Duration::from_secs(1), harness.supervisor.drive())
        .await
        .assert_value()
        .assert_value();
    assert!(matches!(terminal, TerminalResult::Succeeded { .. }));
    assert_eq!(harness.driver.starts("fast"), 1);
    assert_eq!(harness.driver.starts("slow"), 0);
    assert_eq!(harness.sessions.opened.load(Ordering::SeqCst), 1);
    let stored = stored_run(&harness.ledger).await;
    let slow = stored
        .snapshot
        .executions
        .values()
        .find(|execution| execution.reference.node.as_str() == "slow")
        .assert_value();
    assert!(matches!(slow.state, NodeState::Voided { .. }));
    assert_no_harness_started(harness, "slow").await;
}

#[tokio::test(start_paused = true)]
async fn credential_retry_does_not_reset_the_workers_remaining_deadline() {
    let resolver = Resolver::new(
        "worker",
        [
            Reply::Fail(ConnectionResolutionError::Unavailable),
            Reply::Ready,
        ],
    );
    let harness = with_resolver(worker_graph(Some(7_500)), resolver).await;
    harness
        .driver
        .state()
        .scripts
        .insert("worker".to_owned(), VecDeque::from([Behavior::Hang]));
    let started = tokio::time::Instant::now();
    harness.supervisor.drive().await.assert_value();
    assert_eq!(started.elapsed(), Duration::from_millis(7_500));
    assert_eq!(harness.driver.starts("worker"), 1);
    assert_eq!(harness.driver.cancellations("worker"), 1);
}
