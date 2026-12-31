//! Benchmark runs: the preparation of a normal local run with input and graph from a scenario, or
//! from the grader of its result.
use std::path::PathBuf;

use openengine_cluster_protocol::{
    GraphNode, NodeName, NodeRuntimeBinding, RunTitle, RuntimePlan, StepNode, UniformRuntimePlan,
    VerifierNode, WorkerRef,
};
use serde_json::Value;

use super::profiles::{
    from_profile, load_expanded_profile, profile_not_found, resolve_run_profile, validate_profile,
};
use super::{
    ResolvedRunProfile, SubmissionInput, fresh_submission_key,
    prepare_validated_submission_with_environment,
};
use crate::native_v2_cli::execution::CliExecutionContext;
use crate::native_v2_cli::{
    LocalRunProfileStore, NativeV2CliBackend, NativeV2CliError, PreparedRunRequest,
    ProfileQualifier, ProfileReference, RunCommand, RunGraph, RunInput, RunRuntime, RunSelection,
    definition, local,
};
use crate::native_v2_comment_delivery::contract::COMMENT_DELIVERY_WORKER_REF;
use crate::native_v2_delivery::DeliveryMode;
use crate::native_v2_issue_delivery::contract::ISSUE_DELIVERY_WORKER_REF;
use crate::native_v2_runtime_config::replace_agents;

/// What a scenario or a grader fixes about its runs. The paths can be opened as they are.
pub(in crate::native_v2_cli) struct BenchmarkSubmission {
    pub(in crate::native_v2_cli) title: RunTitle,
    pub(in crate::native_v2_cli) input: Value,
    pub(in crate::native_v2_cli) work: BenchmarkWork,
}

pub(in crate::native_v2_cli) enum BenchmarkWork {
    /// The measured task.
    Scenario(BenchmarkWorkflow),
    /// The review of a result. Its definitions come from files or from an earlier grading.
    Grader {
        graph: RunGraph,
        runtime: RunRuntime,
    },
}

/// The workflow of the measured task.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::native_v2_cli) struct BenchmarkWorkflow {
    pub(in crate::native_v2_cli) source: WorkflowSource,
    /// Uniform runtime config for all agent nodes of the plan that `source` gives.
    pub(in crate::native_v2_cli) uniform_runtime: Option<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::native_v2_cli) enum WorkflowSource {
    Graph {
        graph: PathBuf,
        runtime_plan: PathBuf,
    },
    Profile {
        /// The default profile when absent.
        reference: Option<ProfileReference>,
        /// Replaces the plan saved with the profile.
        runtime_plan: Option<PathBuf>,
    },
}

impl WorkflowSource {
    fn selection(&self) -> RunSelection {
        match self {
            Self::Graph {
                graph,
                runtime_plan,
            } => RunSelection::Inline {
                graph: RunGraph::File(graph.clone()),
                runtime: RunRuntime::Exact(runtime_plan.clone()),
            },
            Self::Profile { reference, .. } => RunSelection::Profile(reference.clone()),
        }
    }
}

impl BenchmarkWorkflow {
    /// Whether the plan that belongs to the graph or profile itself does not run as it is.
    fn replaces_runtime(&self) -> bool {
        let replaces_saved_plan = matches!(
            self.source,
            WorkflowSource::Profile {
                runtime_plan: Some(_),
                ..
            }
        );
        replaces_saved_plan || self.uniform_runtime.is_some()
    }
}

impl BenchmarkWork {
    fn selection(&self) -> RunSelection {
        match self {
            Self::Scenario(workflow) => workflow.source.selection(),
            Self::Grader { graph, runtime } => RunSelection::Inline {
                graph: graph.clone(),
                runtime: runtime.clone(),
            },
        }
    }
}

/// Admits the scenario's run without starting anything. The caller adds workspace and source.
pub(in crate::native_v2_cli) async fn prepare_benchmark<B: NativeV2CliBackend>(
    submission: BenchmarkSubmission,
    context: &CliExecutionContext<'_, B>,
) -> Result<PreparedRunRequest, NativeV2CliError> {
    let run = RunCommand {
        controller: local::LocalControllerMode::Detached,
        target: None,
        cwd: None,
        worktree: None,
        source_connection: None,
        source_forge: None,
        title: submission.title,
        selection: submission.work.selection(),
        environment: None,
        // The prepared value below takes precedence, so no file is read.
        input: RunInput::File(PathBuf::new()),
        repository: None,
        branch: None,
        revision: None,
        detach: false,
        validate_only: false,
        submission_key: None,
        forward_github_token: false,
        workspace: None,
    };
    if let RunSelection::Profile(reference) = &run.selection {
        require_local(reference.as_ref())?;
    }
    let mut resolved = match &submission.work {
        BenchmarkWork::Scenario(workflow) if workflow.replaces_runtime() => {
            replaced_runtime(workflow).await?
        }
        _ => resolve_run_profile(&run, context.backend).await?,
    };
    refuse_delivery(&resolved, &submission.work)?;
    refuse_script_effect(&resolved, &submission.work)?;
    // Repeated runs of one task must neither change the lessons they are measured with nor pay
    // for learning them. Recall stays as configured.
    resolved.runtime.global_agents_mut().postmortem.enabled = false;
    let input = SubmissionInput {
        initial_input: Some(submission.input),
        review_source: None,
        environment: None,
    };
    prepare_validated_submission_with_environment(&run, resolved, context.environment, input).await
}

/// The same admitted run under identities of its own.
pub(in crate::native_v2_cli) fn another_run(
    prepared: &PreparedRunRequest,
) -> Result<PreparedRunRequest, NativeV2CliError> {
    let mut request = prepared.clone();
    request.run_id = openengine_cluster_protocol::RunId::new(uuid::Uuid::now_v7().to_string());
    request.intent.submission_key = fresh_submission_key()?;
    Ok(request)
}

pub(in crate::native_v2_cli) fn require_local(
    reference: Option<&ProfileReference>,
) -> Result<(), NativeV2CliError> {
    match reference {
        Some(ProfileReference {
            qualifier: Some(ProfileQualifier::User | ProfileQualifier::Org),
            name,
        }) => Err(NativeV2CliError::Usage(format!(
            "benchmark runs are local and cannot use the target profile {name}; name a local \
             profile in the scenario's `profile` or with --profile"
        ))),
        _ => Ok(()),
    }
}

/// An exact plan names the nodes of the authored graph, so it is exchanged before imports are
/// expanded. A uniform configuration also covers the agents of imported profiles, so it is applied
/// afterwards. Only the resulting plan is validated, as the replaced settings do not matter.
async fn replaced_runtime(
    workflow: &BenchmarkWorkflow,
) -> Result<ResolvedRunProfile, NativeV2CliError> {
    let uniform = workflow
        .uniform_runtime
        .as_deref()
        .map(|path| definition::read::<UniformRuntimePlan>("uniform runtime config", path))
        .transpose()?;
    let mut resolved = expanded_source(&workflow.source)?;
    if let Some(uniform) = uniform {
        resolved.runtime = replace_agents(uniform, resolved.runtime);
    }
    validate_profile(&resolved.graph, &resolved.runtime).await?;
    Ok(resolved)
}

fn expanded_source(source: &WorkflowSource) -> Result<ResolvedRunProfile, NativeV2CliError> {
    match source {
        WorkflowSource::Graph {
            graph,
            runtime_plan,
        } => {
            let (graph, runtime) = load_expanded_profile(
                &RunGraph::File(graph.clone()),
                &RunRuntime::Exact(runtime_plan.clone()),
                None,
            )?;
            Ok(ResolvedRunProfile {
                profile_name: None,
                graph,
                runtime,
                remote_selector: None,
            })
        }
        WorkflowSource::Profile {
            reference,
            runtime_plan,
        } => {
            let reference = reference.as_ref();
            let runtime = runtime_plan
                .as_deref()
                .map(|path| definition::read::<RuntimePlan>("runtime config", path))
                .transpose()?;
            LocalRunProfileStore::production()?
                .expanded_with_runtime(reference.map(|reference| &reference.name), runtime)?
                .map(|profile| from_profile(profile, None))
                .ok_or_else(|| profile_not_found(reference))
        }
    }
}

/// A repeated run must not publish anything, and removing the node would measure another graph.
fn refuse_delivery(
    resolved: &ResolvedRunProfile,
    work: &BenchmarkWork,
) -> Result<(), NativeV2CliError> {
    let Some(node) = delivery_node(&resolved.graph.root) else {
        return Ok(());
    };
    let (who, remedy) = match work {
        BenchmarkWork::Scenario(_) => (
            "a benchmark run",
            "select a profile or a graph without delivery with `profile` or `graph` in the \
             scenario, or such a profile with --profile",
        ),
        BenchmarkWork::Grader { .. } => ("a grader", "give the grader a `graph` without delivery"),
    };
    Err(NativeV2CliError::Usage(format!(
        "node {node:?} in the graph{origin} delivers to a repository, comment or issue, which \
         {who} must not do; {remedy}",
        node = node.as_str(),
        origin = origin(resolved)
    )))
}

/// The effect journal is shared by all local runs. A benchmark would act on the external system
/// and leave a receipt that later runs replay instead of doing their work.
fn refuse_script_effect(
    resolved: &ResolvedRunProfile,
    work: &BenchmarkWork,
) -> Result<(), NativeV2CliError> {
    let declared = resolved.runtime.nodes().iter().find(|(_, binding)| {
        matches!(
            binding,
            NodeRuntimeBinding::Script {
                effect: Some(_),
                ..
            }
        )
    });
    let Some((node, _)) = declared else {
        return Ok(());
    };
    let (who, remedy) = match work {
        BenchmarkWork::Scenario(_) => (
            "a repeated benchmark run",
            "select a `graph`, `profile` or `runtimePlan` without it in the scenario, or use \
             --profile or --runtime-config",
        ),
        BenchmarkWork::Grader { .. } => ("a grader", "give the grader a `runtimePlan` without it"),
    };
    Err(NativeV2CliError::Usage(format!(
        "the script of node {node:?} in the graph{origin} declares an external `effect`, which \
         {who} would really perform and record in your effect journal; {remedy}",
        node = node.as_str(),
        origin = origin(resolved)
    )))
}

fn origin(resolved: &ResolvedRunProfile) -> String {
    resolved
        .profile_name
        .as_ref()
        .map_or_else(String::new, |name| format!(" of profile {}", name.as_str()))
}

fn delivery_node(root: &GraphNode) -> Option<&NodeName> {
    if let GraphNode::Step(StepNode { name, worker, .. })
    | GraphNode::Verifier(VerifierNode { name, worker, .. }) = root
        && is_delivery_worker(worker)
    {
        return Some(name);
    }
    openengine_cluster_server::graph_verifier::graph_node_children(root)
        .into_iter()
        .find_map(delivery_node)
}

fn is_delivery_worker(worker: &WorkerRef) -> bool {
    DeliveryMode::from_worker(worker).is_some()
        || matches!(
            worker.as_str(),
            COMMENT_DELIVERY_WORKER_REF | ISSUE_DELIVERY_WORKER_REF
        )
}
