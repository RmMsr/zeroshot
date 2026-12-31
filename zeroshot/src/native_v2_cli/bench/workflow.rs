//! Which workflow a benchmark runs: the scenario's own, or the one that options of `bench run` name.
use std::path::PathBuf;

use super::super::support::invalid;
use super::super::{NativeV2CliError, ProfileReference};
use crate::native_v2_cli::execution::{BenchmarkWorkflow, WorkflowSource, require_local};

/// The options of one invocation. Paths are relative to the folder in which the user started it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Overrides {
    pub(super) profile: Option<ProfileReference>,
    pub(super) runtime: Option<RuntimeOverride>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum RuntimeOverride {
    Exact(PathBuf),
    /// One configuration for all agent nodes of the plan that would have been used without it.
    Uniform(PathBuf),
}

impl Overrides {
    pub(super) fn are_given(&self) -> bool {
        *self != Self::default()
    }

    /// An option wins over the scenario's field that it replaces. A named profile replaces the
    /// scenario's `graph` together with its `runtimePlan`, because that plan belongs to that graph.
    /// A `runtimePlan` without a `graph` could be meant for any profile, so then the caller decides.
    pub(super) fn applied_to(
        self,
        scenario: WorkflowSource,
    ) -> Result<BenchmarkWorkflow, NativeV2CliError> {
        require_local(self.profile.as_ref())?;
        let source = match (self.profile, scenario) {
            (None, scenario) => scenario,
            (
                Some(reference),
                WorkflowSource::Profile {
                    runtime_plan: Some(plan),
                    ..
                },
            ) if self.runtime.is_none() => return Err(ambiguous(&reference, &plan)),
            (Some(reference), _) => WorkflowSource::Profile {
                reference: Some(reference),
                runtime_plan: None,
            },
        };
        Ok(match self.runtime {
            None => BenchmarkWorkflow {
                source,
                uniform_runtime: None,
            },
            Some(RuntimeOverride::Exact(plan)) => BenchmarkWorkflow {
                source: with_plan(source, plan),
                uniform_runtime: None,
            },
            Some(RuntimeOverride::Uniform(config)) => BenchmarkWorkflow {
                source,
                uniform_runtime: Some(config),
            },
        })
    }
}

fn with_plan(source: WorkflowSource, plan: PathBuf) -> WorkflowSource {
    match source {
        WorkflowSource::Graph { graph, .. } => WorkflowSource::Graph {
            graph,
            runtime_plan: plan,
        },
        WorkflowSource::Profile { reference, .. } => WorkflowSource::Profile {
            reference,
            runtime_plan: Some(plan),
        },
    }
}

fn ambiguous(reference: &ProfileReference, plan: &std::path::Path) -> NativeV2CliError {
    let name = &reference.name;
    invalid(&format!(
        "--profile {name} is ambiguous, because the scenario names a `runtimePlan` without a \
         `graph`: either that plan or the one saved with profile {name} could be meant. Name the \
         plan to use: pass `--runtime-config {plan}` to keep the plan of the scenario, or store the \
         `runtime` that `zeroshot profile show {name}` prints in a file and pass that",
        plan = plan.display()
    ))
}

#[cfg(test)]
#[path = "workflow/tests.rs"]
mod tests;
