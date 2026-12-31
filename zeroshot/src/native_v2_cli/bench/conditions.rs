//! The conditions under which a measured run started, for the run and for each agent node.
use std::collections::{BTreeMap, BTreeSet};

use openengine_cluster_protocol::{
    ActiveMemoryConfig, GraphSpec, HarnessId, ModelId, NodeName, NodeRuntimeBinding,
    PositiveInteger, PostmortemConfig, ProviderId, ReasoningEffort, RunSize, RuntimePlan,
    RuntimeLane, Sha256Digest,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::super::support::invalid;
use super::super::{NativeV2CliError, TargetRunIntent};
use super::delivery::DeliveryLevel;
use super::digest::sorted_digest;
use crate::native_v2_admission::resolve_runtime_size;
use crate::native_v2_hosting::host_run_sizes;
use crate::native_v2_observability::history::breakdown::{NodeBreakdown, RunBreakdown};
use crate::native_v2_portable_controller::ControllerConditions;

/// The only place where benchmarks run.
pub(super) const TARGET: &str = "local";

/// All of this is part of the fingerprint, so a value that says nothing about the conditions does not
/// belong here. Null means unknown, except for [`NodeConditions::effort`]. Most of it is fixed before
/// the run starts and is equal for runs that start alike. Which models answer shows only while the run goes on, see
/// [`NodeConditions::resolved_models`]: runs that started alike can differ there.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Conditions {
    zeroshot_version: String,
    target: String,
    /// The requested level. What was really delivered is a result and belongs to the sample.
    delivery: DeliveryLevel,
    size: RunSize,
    graph: SampledGraph,
    runtime_plan: SampledPlan,
    active_memory: MemoryConditions,
    /// The agent nodes. The runtime plan covers all others.
    nodes: BTreeMap<NodeName, NodeConditions>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SampledGraph {
    digest: Sha256Digest,
    spec: GraphSpec,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SampledPlan {
    digest: Sha256Digest,
    plan: RuntimePlan,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct MemoryConditions {
    repository: bool,
    graph: bool,
    /// Identity of the lessons that the run read. A run without lessons has the digest of an empty
    /// list.
    lessons_digest: Option<Sha256Digest>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct NodeConditions {
    harness: HarnessId,
    harness_version: Option<String>,
    provider: ProviderId,
    /// As the plan requests it, which can be an alias.
    model: ModelId,
    /// The models that answered the node's own agent, as its harness reported them. Null when that
    /// is not known for all of its executions, when the run did not reach the node, and in records from
    /// before this field. The requested model never stands in for it, and it is never empty.
    #[serde(default)]
    resolved_models: Option<BTreeSet<ModelId>>,
    /// Null when the plan sets none, which is known. What the agent then does depends on its lane, see
    /// [`Conditions::unset_efforts`].
    effort: Option<ReasoningEffort>,
}

impl Conditions {
    /// Everything that is fixed before the run starts. What only its controller knows, or only its
    /// history shows, is unknown.
    pub(super) fn planned(
        intent: &TargetRunIntent,
        delivery: DeliveryLevel,
    ) -> Result<Self, NativeV2CliError> {
        let plan = normalized(&intent.runtime)?;
        let size = plan
            .size
            .clone()
            .ok_or_else(|| invalid("the runtime plan has no run size"))?;
        let nodes = plan
            .nodes()
            .iter()
            .filter_map(|(name, binding)| {
                let NodeRuntimeBinding::Agent { model, effort, .. } = binding else {
                    return None;
                };
                let lane = plan.effective_lane(binding)?;
                let node = NodeConditions {
                    harness: lane.harness,
                    harness_version: None,
                    provider: lane.provider,
                    model: model.clone(),
                    resolved_models: None,
                    effort: *effort,
                };
                Some((name.clone(), node))
            })
            .collect();
        let memory = plan.active_memory();
        Ok(Self {
            zeroshot_version: env!("CARGO_PKG_VERSION").to_owned(),
            target: TARGET.to_owned(),
            delivery,
            size,
            graph: SampledGraph {
                digest: sorted_digest(&intent.graph)?,
                spec: intent.graph.clone(),
            },
            active_memory: MemoryConditions {
                repository: memory.repository,
                graph: memory.graph,
                lessons_digest: None,
            },
            nodes,
            runtime_plan: SampledPlan {
                digest: sorted_digest(&plan)?,
                plan,
            },
        })
    }

    /// Adds what the controller of the run recorded.
    pub(super) fn observed(mut self, facts: ControllerConditions) -> Self {
        self.active_memory.lessons_digest = facts.lessons_digest;
        for node in self.nodes.values_mut() {
            node.harness_version = facts.harness_versions.get(&node.harness).cloned();
        }
        self
    }

    /// Adds the models that answered in the run. Without a breakdown they stay unknown.
    pub(super) fn resolved(mut self, breakdown: Option<&RunBreakdown>) -> Self {
        for entry in breakdown.into_iter().flat_map(|run| &run.nodes) {
            if let NodeBreakdown::Executable(executable) = entry
                && let Some(node) = self.nodes.get_mut(&executable.node)
            {
                node.resolved_models.clone_from(&executable.resolved_models);
            }
        }
        self
    }

    /// The path of fields of [`NodeConditions::resolved_models`].
    pub(super) fn resolved_models_part(node: &NodeName) -> String {
        format!("nodes.{node}.resolvedModels")
    }

    /// The path of fields of [`NodeConditions::effort`] for every agent node.
    pub(super) fn effort_parts(&self) -> BTreeSet<String> {
        self.nodes.keys().map(effort_part).collect()
    }

    /// The path of fields and the lane of every effort that the plan does not set.
    pub(super) fn unset_efforts(&self) -> impl Iterator<Item = (String, RuntimeLane)> {
        let unset = self.nodes.iter().filter(|(_, node)| node.effort.is_none());
        unset.map(|(name, node)| {
            let lane = RuntimeLane {
                harness: node.harness.clone(),
                provider: node.provider.clone(),
            };
            (effort_part(name), lane)
        })
    }

    /// The parts of the same node that decide which effort its harness chooses by default.
    pub(super) fn parts_behind_default_effort(effort_part: &str) -> [String; 3] {
        ["harness", "harnessVersion", "resolvedModels"].map(|field| beside(effort_part, field))
    }

    /// The parts of the same node that request its model. They say something about the default effort
    /// only while the models that answered are not known.
    pub(super) fn parts_requesting_model(effort_part: &str) -> [String; 2] {
        ["model", "provider"].map(|field| beside(effort_part, field))
    }

    /// The path of fields of [`NodeConditions::resolved_models`] of the same node.
    pub(super) fn resolved_models_beside(effort_part: &str) -> String {
        beside(effort_part, "resolvedModels")
    }

    /// Whether null in the part with this path of fields means that Zeroshot does not know the
    /// value. That holds for all that [`Self::observed`] and [`Self::resolved`] add, when nobody
    /// reported it.
    pub(super) fn null_is_unknown(part: &str) -> bool {
        part == "activeMemory.lessonsDigest"
            || part.strip_prefix("nodes.").is_some_and(|node| {
                [".harnessVersion", ".resolvedModels"]
                    .iter()
                    .any(|field| node.ends_with(field))
            })
    }

    /// The definitions as they ran, to run them again.
    pub(super) fn definitions(&self) -> (&GraphSpec, &RuntimePlan) {
        (&self.graph.spec, &self.runtime_plan.plan)
    }

    /// Equal for runs that started alike and whose agents were answered by the same models. Unknown
    /// values take part as null. Runs that started alike therefore have different fingerprints when a
    /// node was not reached in one of them, or when its models are unknown there.
    pub(super) fn fingerprint(&self) -> Result<Sha256Digest, NativeV2CliError> {
        sorted_digest(self)
    }
}

const EFFORT: &str = "effort";

fn effort_part(node: &NodeName) -> String {
    format!("nodes.{node}.{EFFORT}")
}

/// The path of another field of the node that has this effort.
fn beside(effort_part: &str, field: &str) -> String {
    let node = effort_part.strip_suffix(EFFORT).unwrap_or(effort_part);
    format!("{node}{field}")
}

/// Reads the conditions of a stored sample. An earlier version recorded only the requested delivery,
/// which leaves the conditions as a whole unknown.
pub(super) fn stored<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Conditions>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let delivery_only = value
        .as_object()
        .is_some_and(|fields| fields.keys().eq(["delivery"]));
    if delivery_only {
        return Ok(None);
    }
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}

/// Brings settings that make no difference to the run to one form, because plans for the same run
/// are equal conditions.
fn normalized(plan: &RuntimePlan) -> Result<RuntimePlan, NativeV2CliError> {
    let mut plan = plan.clone();
    resolve_runtime_size(&mut plan, &host_run_sizes())
        .map_err(|error| invalid(&error.to_string()))?;
    let max_concurrency = PositiveInteger::new(plan.effective_max_concurrency())
        .map_err(|error| invalid(&error.to_string()))?;
    plan.max_concurrency = Some(max_concurrency);
    normalize_lanes(&mut plan);
    let defaults = ActiveMemoryConfig::default();
    let memory = plan.active_memory_mut();
    if !memory.repository {
        memory.hook_injection_tokens = defaults.hook_injection_tokens;
    }
    if !memory.graph {
        memory.node_injection_tokens = defaults.node_injection_tokens;
    }
    let postmortem = &mut plan.global_agents_mut().postmortem;
    if !postmortem.enabled {
        *postmortem = PostmortemConfig {
            enabled: false,
            ..Default::default()
        };
    }
    Ok(plan)
}

/// The run-level lane is only the default of agent nodes without their own, so the same lanes can
/// be written in several ways. States the first lane in use for the run, and the others per node.
fn normalize_lanes(plan: &mut RuntimePlan) {
    let Some(run_lane) = plan.lanes().into_iter().next() else {
        return;
    };
    let default_lane = plan.lane();
    for binding in plan.nodes_mut().values_mut() {
        if let NodeRuntimeBinding::Agent { lane, .. } = binding {
            let effective = lane.take().unwrap_or_else(|| default_lane.clone());
            *lane = (effective != run_lane).then_some(effective);
        }
    }
    plan.harness = run_lane.harness;
    plan.provider = run_lane.provider;
}

#[cfg(test)]
#[path = "conditions/tests.rs"]
mod tests;
