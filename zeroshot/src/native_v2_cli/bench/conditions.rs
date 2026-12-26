//! The conditions under which a measured run started, for the run and for each agent node.
use std::collections::BTreeMap;

use openengine_cluster_protocol::{
    GraphSpec, HarnessId, ModelId, NodeName, NodeRuntimeBinding, ProviderId, ReasoningEffort,
    RunSize, RuntimePlan, Sha256Digest,
};
use serde::{Deserialize, Serialize};

use super::super::support::invalid;
use super::super::{NativeV2CliError, TargetRunIntent};
use super::digest::sorted_digest;
use crate::native_v2_admission::resolve_runtime_size;
use crate::native_v2_hosting::host_run_sizes;
use crate::native_v2_portable_controller::ControllerConditions;

/// The only place where benchmarks run.
const TARGET: &str = "local";

/// Nothing in here may differ between two runs under equal conditions, because all of it is part of
/// the fingerprint. Null means unknown.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Conditions {
    zeroshot_version: String,
    target: String,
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
    model: ModelId,
    /// Null when the plan sets none: the harness then uses a default that Zeroshot does not know.
    effort: Option<ReasoningEffort>,
}

impl Conditions {
    /// Everything that the submitted request fixes. What only the controller knows is unknown.
    pub(super) fn planned(intent: &TargetRunIntent) -> Result<Self, NativeV2CliError> {
        // A plan that omits the size and one that states the same size are equal conditions.
        let mut plan = intent.runtime.clone();
        resolve_runtime_size(&mut plan, &host_run_sizes())
            .map_err(|error| invalid(&error.to_string()))?;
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
                    effort: *effort,
                };
                Some((name.clone(), node))
            })
            .collect();
        let memory = plan.active_memory();
        Ok(Self {
            zeroshot_version: env!("CARGO_PKG_VERSION").to_owned(),
            target: TARGET.to_owned(),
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

    /// Two runs under equal conditions have the same fingerprint. Unknown values take part as null.
    pub(super) fn fingerprint(&self) -> Result<Sha256Digest, NativeV2CliError> {
        sorted_digest(self)
    }
}

#[cfg(test)]
#[path = "conditions/tests.rs"]
mod tests;
