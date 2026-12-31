//! What each node of an ended run did, derived from its ledger.
use std::collections::{BTreeMap, BTreeSet};

use openengine_cluster_protocol::{
    GraphNode, ModelId, NodeName, RunId, TokenUsage, UnixTimestampMillis,
};
use openengine_cluster_server::admission::VerifiedGraph;
use openengine_cluster_server::graph_verifier::graph_node_children;

use crate::full_v1_reducer::{ExecutionId, FullV1Reducer, LoopRounds, ReductionInput};
use crate::native_v2_contract::{InvocationMeasurement, NodeRuntimeBinding};
use crate::native_v2_supervisor::{durable_history, next_execution, next_node_instance_for};
use crate::v2_run_ledger::{
    RunEvent, RunLedger, RunLedgerError, StoredRun, StoredRunEvent, add_usage, cursor_sequence,
    initial_cursor, merge_usage,
};

/// `None` anywhere in here means unknown, never zero.
#[derive(Clone, Debug, PartialEq)]
pub struct RunBreakdown {
    /// Every executable node and every loop of the admitted graph in graph order, also those that
    /// the run never reached. The items of a map share the entries of its body.
    pub nodes: Vec<NodeBreakdown>,
    /// Time in which at least one execution was open. Parallel executions count once.
    pub busy_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeBreakdown {
    Executable(ExecutableBreakdown),
    Loop {
        node: NodeName,
        rounds: Option<LoopRounds>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExecutableBreakdown {
    pub node: NodeName,
    pub is_verifier: bool,
    pub executions: u64,
    /// Executions that repeat a failed attempt of the same visit.
    pub attempt_retries: u64,
    pub time: TimeSplit,
    /// `None` when no execution reported usage.
    pub token_usage: Option<TokenUsage>,
    pub cost: CostSum,
    /// The models that answered the node's own agent in any of its executions, never an empty set.
    /// `None` when that is not known for each of them, and for nodes that are not agents.
    pub resolved_models: Option<BTreeSet<ModelId>>,
}

/// Time of executions, split as [`InvocationMeasurement`] defines it. Known parts add up to the
/// total.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimeSplit {
    pub total_ms: Option<u64>,
    pub agent_ms: Option<u64>,
    pub tool_ms: Option<u64>,
    pub waiting_ms: Option<u64>,
}

impl TimeSplit {
    pub const ZERO: Self = Self {
        total_ms: Some(0),
        agent_ms: Some(0),
        tool_ms: Some(0),
        waiting_ms: Some(0),
    };
    const UNKNOWN: Self = Self {
        total_ms: None,
        agent_ms: None,
        tool_ms: None,
        waiting_ms: None,
    };

    /// A part that is unknown on either side is unknown in the sum.
    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        let add = |left: Option<u64>, right: Option<u64>| left?.checked_add(right?);
        Self {
            total_ms: add(self.total_ms, other.total_ms),
            agent_ms: add(self.agent_ms, other.agent_ms),
            tool_ms: add(self.tool_ms, other.tool_ms),
            waiting_ms: add(self.waiting_ms, other.waiting_ms),
        }
    }
}

/// Sum of the costs that harnesses stated, in billionths of a US dollar.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CostSum {
    /// `None` when no model work stated a cost.
    pub nano_usd: Option<u64>,
    /// Some model work stated no cost, so the sum is only a part.
    pub incomplete: bool,
}

impl CostSum {
    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        let incomplete = self.incomplete || other.incomplete;
        match (self.nano_usd, other.nano_usd) {
            (Some(left), Some(right)) => match left.checked_add(right) {
                Some(total) => Self {
                    nano_usd: Some(total),
                    incomplete,
                },
                None => Self::UNSTATED,
            },
            (left, right) => Self {
                nano_usd: left.or(right),
                incomplete,
            },
        }
    }

    const UNSTATED: Self = Self {
        nano_usd: None,
        incomplete: true,
    };
}

/// `None` when the recorded history cannot be read. A history that cannot be reduced leaves only
/// the loop rounds unknown.
pub(crate) async fn run_breakdown(ledger: &dyn RunLedger, id: &RunId) -> Option<RunBreakdown> {
    let stored = ledger.get(id).await.ok().flatten()?;
    let executions = read_executions(ledger, id).await.ok().flatten()?;
    // Pure graph work never occupies an async reactor thread.
    tokio::task::spawn_blocking(move || break_down(stored, &executions))
        .await
        .ok()
}

type Executions = BTreeMap<ExecutionId, Execution>;

async fn read_executions(
    ledger: &dyn RunLedger,
    id: &RunId,
) -> Result<Option<Executions>, RunLedgerError> {
    let mut executions = Executions::new();
    let mut cursor = initial_cursor();
    loop {
        let page = ledger.snapshot_and_tail(id, Some(&cursor)).await?;
        for event in &page.events {
            record(&mut executions, event)?;
        }
        if let Some(last) = page.events.last() {
            cursor = last.cursor.clone();
        }
        if cursor_sequence(&cursor)? >= cursor_sequence(&page.snapshot.cursor)? {
            return Ok(Some(executions));
        }
        if page.events.is_empty() {
            return Ok(None);
        }
    }
}

struct Execution {
    node: NodeName,
    repeated_attempt: bool,
    started: Option<UnixTimestampMillis>,
    settled: Option<UnixTimestampMillis>,
    invocations: Vec<Option<InvocationMeasurement>>,
    token_usage: Option<TokenUsage>,
}

/// Imported `PriorExecution` events are work of an earlier run and count nowhere except in the loop
/// rounds, which are read from the whole history.
fn record(executions: &mut Executions, stored: &StoredRunEvent) -> Result<(), RunLedgerError> {
    match &stored.event {
        RunEvent::NodeStarted {
            reference, attempt, ..
        } => {
            executions.insert(
                reference.execution,
                Execution {
                    node: reference.node.clone(),
                    repeated_attempt: attempt.get() > 1,
                    started: stored.recorded_at,
                    settled: None,
                    invocations: Vec::new(),
                    token_usage: None,
                },
            );
        }
        RunEvent::NodeCompleted { completion } => {
            settle(executions, completion.reference.execution, stored);
        }
        RunEvent::ExecutionVoided { reference, .. } => {
            settle(executions, reference.execution, stored);
        }
        // Only executions that the run holds are open here: requests, waits and parked branches. They
        // wait until the run stops waiting, unless a later event states their real end.
        RunEvent::Suspended { .. } | RunEvent::Terminal { .. } => {
            for execution in executions.values_mut() {
                execution.settled = execution.settled.or(stored.recorded_at);
            }
        }
        RunEvent::InvocationMeasured {
            execution,
            measurement,
        } => {
            if let Some(execution) = executions.get_mut(execution) {
                execution.invocations.push(measurement.clone());
            }
        }
        RunEvent::TokenUsageObserved { execution, usage } => {
            if let Some(execution) = executions.get_mut(execution) {
                add_usage(&mut execution.token_usage, usage.as_ref())?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn settle(executions: &mut Executions, id: ExecutionId, stored: &StoredRunEvent) {
    if let Some(execution) = executions.get_mut(&id) {
        execution.settled = stored.recorded_at;
    }
}

impl Execution {
    fn interval(&self) -> Option<(u64, u64)> {
        let (started, settled) = (self.started?.get(), self.settled?.get());
        Some((started, settled.max(started)))
    }

    fn time(&self, binding: Option<&NodeRuntimeBinding>) -> TimeSplit {
        let Some(total) = self.interval().map(|(started, settled)| settled - started) else {
            return TimeSplit::UNKNOWN;
        };
        let known = |agent_ms, tool_ms, waiting_ms| TimeSplit {
            total_ms: Some(total),
            agent_ms: Some(agent_ms),
            tool_ms: Some(tool_ms),
            waiting_ms: Some(waiting_ms),
        };
        match binding {
            Some(NodeRuntimeBinding::Agent { .. }) => self.agent_time(total),
            Some(NodeRuntimeBinding::Decision { .. }) => known(total, 0, 0),
            // A delivery runs like a script: its commands and requests are the work itself.
            Some(
                NodeRuntimeBinding::Script { .. }
                | NodeRuntimeBinding::GitDelivery { .. }
                | NodeRuntimeBinding::CommentDelivery { .. }
                | NodeRuntimeBinding::IssueDelivery { .. },
            ) => known(0, total, 0),
            Some(NodeRuntimeBinding::Request {}) => known(0, 0, total),
            None => TimeSplit {
                total_ms: Some(total),
                ..TimeSplit::UNKNOWN
            },
        }
    }

    /// The measurements use a monotonic clock and the execution the ledger's wall clock, so they
    /// are cut to the execution's time.
    fn agent_time(&self, total: u64) -> TimeSplit {
        let unsplit = TimeSplit {
            total_ms: Some(total),
            ..TimeSplit::UNKNOWN
        };
        let Some(measurements) = self.measurements() else {
            return unsplit;
        };
        let duration = measurements
            .iter()
            .fold(0_u64, |sum, one| sum.saturating_add(one.duration_ms))
            .min(total);
        let tool_ms = measurements
            .iter()
            .try_fold(0_u64, |sum, one| Some(sum.saturating_add(one.tool_ms?)))
            .map(|tool_ms| tool_ms.min(duration));
        TimeSplit {
            agent_ms: tool_ms.map(|tool_ms| duration - tool_ms),
            tool_ms,
            waiting_ms: Some(total - duration),
            ..unsplit
        }
    }

    /// `None` without any measurement, as in ledgers from before they existed, or when one was lost.
    fn measurements(&self) -> Option<Vec<InvocationMeasurement>> {
        let measurements: Option<Vec<_>> = self.invocations.iter().cloned().collect();
        measurements.filter(|measurements| !measurements.is_empty())
    }

    /// An agent that may have run a harness without any record of its usage.
    fn lost_usage(&self, binding: Option<&NodeRuntimeBinding>) -> bool {
        let started_no_harness = self.measurements().is_some_and(|measurements| {
            measurements
                .iter()
                .all(InvocationMeasurement::started_no_harness)
        });
        matches!(binding, Some(NodeRuntimeBinding::Agent { .. }))
            && self.token_usage.is_none()
            && !started_no_harness
    }

    fn cost(&self, binding: Option<&NodeRuntimeBinding>) -> CostSum {
        match binding {
            Some(NodeRuntimeBinding::Agent { .. }) if self.invocations.is_empty() => {
                CostSum::UNSTATED
            }
            Some(NodeRuntimeBinding::Agent { .. }) => self
                .invocations
                .iter()
                .map(|measurement| match measurement {
                    // No model work, as opposed to model work that cost nothing.
                    Some(measurement) if measurement.started_no_harness() => CostSum::default(),
                    Some(InvocationMeasurement {
                        cost_nano_usd: Some(nano_usd),
                        ..
                    }) => CostSum {
                        nano_usd: Some(*nano_usd),
                        incomplete: false,
                    },
                    _ => CostSum::UNSTATED,
                })
                .fold(CostSum::default(), CostSum::plus),
            // The decision API states no cost for its model call.
            Some(NodeRuntimeBinding::Decision { .. }) if self.token_usage.is_some() => {
                CostSum::UNSTATED
            }
            _ => CostSum::default(),
        }
    }
}

fn break_down(stored: StoredRun, executions: &Executions) -> RunBreakdown {
    let mut nodes = Vec::new();
    let mut pending = vec![&stored.admitted.graph.root];
    while let Some(node) = pending.pop() {
        let mut children = graph_node_children(node);
        children.reverse();
        pending.extend(children);
        match node {
            GraphNode::Step(_) | GraphNode::Verifier(_) => {
                let binding = stored.admitted.runtime.nodes().get(node.name());
                let own: Vec<_> = executions
                    .values()
                    .filter(|execution| &execution.node == node.name())
                    .collect();
                let is_verifier = matches!(node, GraphNode::Verifier(_));
                let mut entry = ExecutableBreakdown::unreached(node.name(), is_verifier);
                own.iter()
                    .for_each(|execution| entry.add(execution, binding));
                if matches!(binding, Some(NodeRuntimeBinding::Agent { .. })) {
                    entry.resolved_models = resolved_models(&own);
                }
                nodes.push(NodeBreakdown::Executable(entry));
            }
            GraphNode::Loop(_) => nodes.push(NodeBreakdown::Loop {
                node: node.name().clone(),
                rounds: None,
            }),
            _ => {}
        }
    }
    if let Some(loops) = loop_rounds(&stored) {
        for entry in &mut nodes {
            if let NodeBreakdown::Loop { node, rounds } = entry {
                *rounds = Some(loops.get(node).copied().unwrap_or_default());
            }
        }
    }
    RunBreakdown {
        nodes,
        busy_ms: busy_time(executions),
    }
}

impl ExecutableBreakdown {
    pub(crate) fn unreached(node: &NodeName, is_verifier: bool) -> Self {
        Self {
            node: node.clone(),
            is_verifier,
            executions: 0,
            attempt_retries: 0,
            time: TimeSplit::ZERO,
            token_usage: None,
            cost: CostSum::default(),
            resolved_models: None,
        }
    }

    fn add(&mut self, execution: &Execution, binding: Option<&NodeRuntimeBinding>) {
        self.executions += 1;
        self.attempt_retries += u64::from(execution.repeated_attempt);
        self.time = self.time.plus(execution.time(binding));
        self.cost = self.cost.plus(execution.cost(binding));
        // The ledger has already accepted the sum over all nodes, so a part of it cannot overflow.
        let _ = merge_usage(&mut self.token_usage, execution.token_usage.as_ref());
        if execution.lost_usage(binding) {
            mark_usage_incomplete(&mut self.token_usage);
        }
    }
}

/// All models of the executions of one agent node. One that is missing would make the others look
/// complete, so every harness that ran has to be known with its models.
fn resolved_models(executions: &[&Execution]) -> Option<BTreeSet<ModelId>> {
    let mut models = BTreeSet::new();
    for execution in executions {
        for measurement in execution.measurements()? {
            if !measurement.started_no_harness() {
                models.extend(measurement.models?);
            }
        }
    }
    (!models.is_empty()).then_some(models)
}

/// Keeps the known tokens as a part of an unknown sum.
pub(crate) fn mark_usage_incomplete(usage: &mut Option<TokenUsage>) {
    // Only adding tokens can fail.
    let _ = add_usage(usage, None);
}

fn busy_time(executions: &Executions) -> Option<u64> {
    let mut intervals: Vec<_> = executions
        .values()
        .map(Execution::interval)
        .collect::<Option<_>>()?;
    intervals.sort_unstable();
    let mut busy = 0;
    let mut covered = 0;
    for (started, settled) in intervals {
        busy += settled.saturating_sub(started.max(covered));
        covered = covered.max(settled);
    }
    Some(busy)
}

fn loop_rounds(stored: &StoredRun) -> Option<BTreeMap<NodeName, LoopRounds>> {
    let executions = durable_history(&stored.snapshot).ok()?;
    let verified = VerifiedGraph {
        compiled_ir: stored.admitted.graph.clone(),
        diagnostics: Vec::new(),
    };
    FullV1Reducer::native_v2(&verified)
        .with_dispatch_limit(0)
        .loop_retries(ReductionInput {
            initial_input: &stored.admitted.initial_input,
            executions: &executions,
            next_node_instance: next_node_instance_for(&stored.snapshot, &executions).ok()?,
            next_execution: next_execution(&executions).ok()?,
        })
        .ok()
}

#[cfg(test)]
#[path = "breakdown_tests.rs"]
mod tests;
