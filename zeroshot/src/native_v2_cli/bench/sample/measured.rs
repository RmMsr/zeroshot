//! What a sample records about the time, usage and cost of its run and of each node.
use openengine_cluster_protocol::{NodeName, TokenUsage};
use serde::{Deserialize, Serialize};

use crate::full_v1_reducer::LoopRounds;
use crate::native_v2_observability::history::breakdown::{
    CostSum, ExecutableBreakdown, NodeBreakdown, RunBreakdown, TimeSplit, mark_usage_incomplete,
};

const NANO_USD_PER_USD: f64 = 1e9;

/// Totals of the run beside its nodes, summed over the nodes. A time or a number of loop rounds is
/// null as soon as that of one node is unknown. A partly known cost is kept with `complete: false`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in super::super) struct Measured {
    pub(in super::super) retries: Option<u64>,
    pub(in super::super) loop_iterations: Option<u64>,
    pub(in super::super) executions: Option<u64>,
    pub(in super::super) attempt_retries: Option<u64>,
    pub(in super::super) time: Option<RunTime>,
    pub(in super::super) cost: Option<Cost>,
    pub(in super::super) nodes: Option<Vec<Node>>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in super::super) struct RunTime {
    pub(in super::super) total_ms: Option<u64>,
    pub(in super::super) agent_ms: Option<u64>,
    pub(in super::super) tool_ms: Option<u64>,
    pub(in super::super) waiting_ms: Option<u64>,
    /// Time of the run in which no node was executing. The delivery comes after the run.
    pub(in super::super) outside_nodes_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in super::super) struct NodeTime {
    total_ms: Option<u64>,
    agent_ms: Option<u64>,
    tool_ms: Option<u64>,
    waiting_ms: Option<u64>,
}

/// Left out when no harness stated a cost.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in super::super) struct Cost {
    pub(in super::super) usd: f64,
    /// False when a part of the model work stated no cost.
    pub(in super::super) complete: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub(in super::super) enum Node {
    Step(ExecutableNode),
    Verifier(ExecutableNode),
    Loop(LoopNode),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in super::super) struct ExecutableNode {
    node: NodeName,
    executions: u64,
    attempt_retries: u64,
    time: NodeTime,
    token_usage: Option<TokenUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cost: Option<Cost>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in super::super) struct LoopNode {
    node: NodeName,
    loop_iterations: Option<u64>,
    retries: Option<u64>,
}

impl Node {
    /// The name of a step or verifier that the run did not reach.
    pub(in super::super) fn unreached(&self) -> Option<&NodeName> {
        match self {
            Self::Step(node) | Self::Verifier(node) => (node.executions == 0).then_some(&node.node),
            Self::Loop(_) => None,
        }
    }
}

/// The usage that the run reports. It is incomplete as well when a node lost a part of its own.
pub(in super::super) fn total_usage(
    reported: Option<TokenUsage>,
    breakdown: Option<&RunBreakdown>,
) -> Option<TokenUsage> {
    let mut total = reported;
    let nodes = breakdown.map_or(&[][..], |breakdown| &breakdown.nodes);
    let lost = nodes.iter().any(|node| match node {
        NodeBreakdown::Executable(node) => node
            .token_usage
            .as_ref()
            .is_some_and(|usage| !usage.complete),
        NodeBreakdown::Loop { .. } => false,
    });
    if lost {
        mark_usage_incomplete(&mut total);
    }
    total
}

impl Measured {
    /// `None` is a breakdown that could not be read. `run_time_ms` is the wall time without the
    /// delivery.
    pub(in super::super) fn new(breakdown: Option<RunBreakdown>, run_time_ms: u64) -> Self {
        let Some(breakdown) = breakdown else {
            return Self::default();
        };
        let mut rounds = Some(LoopRounds::default());
        let (mut executions, mut attempt_retries) = (0, 0);
        let (mut time, mut cost) = (TimeSplit::ZERO, CostSum::default());
        for node in &breakdown.nodes {
            match node {
                NodeBreakdown::Executable(node) => {
                    executions += node.executions;
                    attempt_retries += node.attempt_retries;
                    time = time.plus(node.time);
                    cost = cost.plus(node.cost);
                }
                NodeBreakdown::Loop { rounds: own, .. } => {
                    rounds = rounds.zip(*own).map(|(sum, own)| LoopRounds {
                        visits: sum.visits + own.visits,
                        rounds: sum.rounds + own.rounds,
                    });
                }
            }
        }
        Self {
            retries: rounds.map(LoopRounds::repeated),
            loop_iterations: rounds.map(|rounds| rounds.rounds),
            executions: Some(executions),
            attempt_retries: Some(attempt_retries),
            time: Some(RunTime {
                total_ms: time.total_ms,
                agent_ms: time.agent_ms,
                tool_ms: time.tool_ms,
                waiting_ms: time.waiting_ms,
                outside_nodes_ms: breakdown
                    .busy_ms
                    .map(|busy_ms| run_time_ms.saturating_sub(busy_ms)),
            }),
            cost: stated(cost),
            nodes: Some(breakdown.nodes.into_iter().map(Node::from).collect()),
        }
    }
}

/// Sums stay in whole billionths of a dollar up to here, so rounding cannot build up.
fn stated(cost: CostSum) -> Option<Cost> {
    cost.nano_usd.map(|nano_usd| Cost {
        usd: nano_usd as f64 / NANO_USD_PER_USD,
        complete: !cost.incomplete,
    })
}

impl From<NodeBreakdown> for Node {
    fn from(node: NodeBreakdown) -> Self {
        match node {
            NodeBreakdown::Executable(node) if node.is_verifier => Self::Verifier(node.into()),
            NodeBreakdown::Executable(node) => Self::Step(node.into()),
            NodeBreakdown::Loop { node, rounds } => Self::Loop(LoopNode {
                node,
                loop_iterations: rounds.map(|rounds| rounds.rounds),
                retries: rounds.map(LoopRounds::repeated),
            }),
        }
    }
}

impl From<ExecutableBreakdown> for ExecutableNode {
    fn from(node: ExecutableBreakdown) -> Self {
        Self {
            node: node.node,
            executions: node.executions,
            attempt_retries: node.attempt_retries,
            time: NodeTime {
                total_ms: node.time.total_ms,
                agent_ms: node.time.agent_ms,
                tool_ms: node.time.tool_ms,
                waiting_ms: node.time.waiting_ms,
            },
            token_usage: node.token_usage,
            cost: stated(node.cost),
        }
    }
}
