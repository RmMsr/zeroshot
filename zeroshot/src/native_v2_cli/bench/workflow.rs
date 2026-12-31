//! Which workflow a benchmark runs: the scenario's own, or the one that options of `bench run` name.
use std::path::{Path, PathBuf};

use super::super::support::invalid;
use super::super::{NativeV2CliError, ProfileReference};
use crate::active_memory::hooks::native::shell_quote;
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
    /// A `runtimePlan` without a `graph` could be meant for any profile, so then only an exact plan
    /// tells which one to use. A uniform configuration does not, because it needs a plan to change.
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
            ) if !matches!(self.runtime, Some(RuntimeOverride::Exact(_))) => {
                return Err(ambiguous(&reference, &plan, self.runtime.is_some()));
            }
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

fn ambiguous(reference: &ProfileReference, plan: &Path, with_uniform: bool) -> NativeV2CliError {
    let name = &reference.name;
    let plan = shell_quote(plan);
    let remedy = if with_uniform {
        format!(
            "--uniform-runtime-config changes only the agents of a full plan and does not say which \
             one. Put its settings into the agents of a copy of the plan you mean, either {plan} or \
             the `runtime` that `zeroshot profile show {name}` prints, and replace \
             --uniform-runtime-config with --runtime-config and that copy. Without --profile, the \
             file applies to the plan of the scenario"
        )
    } else {
        format!(
            "Name the plan to use: pass `--runtime-config {plan}` to keep the plan of the scenario, \
             or store the `runtime` that `zeroshot profile show {name}` prints in a file and pass \
             that"
        )
    };
    invalid(&format!(
        "--profile {name} is ambiguous, because the scenario names a `runtimePlan` without a \
         `graph`: either that plan or the one saved with profile {name} could be meant. {remedy}"
    ))
}

#[cfg(test)]
#[path = "workflow/tests.rs"]
mod tests;
