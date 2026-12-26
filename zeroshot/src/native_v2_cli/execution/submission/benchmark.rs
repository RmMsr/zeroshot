//! Benchmark runs: the preparation of a normal local run with input and graph from a scenario.
use std::path::PathBuf;

use openengine_cluster_protocol::{
    GraphNode, NodeName, NodeRuntimeBinding, RunTitle, RuntimePlan, StepNode, VerifierNode,
    WorkerRef,
};
use serde_json::Value;

use super::profiles::{from_profile, profile_not_found, resolve_run_profile, validate_profile};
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

/// What a scenario fixes about its runs. Paths are resolved against the user's checkout.
pub(in crate::native_v2_cli) struct BenchmarkSubmission {
    pub(in crate::native_v2_cli) title: RunTitle,
    pub(in crate::native_v2_cli) input: Value,
    pub(in crate::native_v2_cli) graph: Option<PathBuf>,
    pub(in crate::native_v2_cli) runtime_plan: Option<PathBuf>,
    pub(in crate::native_v2_cli) profile: Option<ProfileReference>,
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
        selection: selection(
            submission.graph,
            submission.runtime_plan.as_ref(),
            &submission.profile,
        ),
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
    let mut resolved = match (&run.selection, submission.runtime_plan) {
        (RunSelection::Profile(reference), Some(plan)) => {
            require_local(reference.as_ref())?;
            replaced_runtime(reference.as_ref(), plan).await?
        }
        (RunSelection::Profile(reference), None) => {
            require_local(reference.as_ref())?;
            resolve_run_profile(&run, context.backend).await?
        }
        (RunSelection::Inline { .. }, _) => resolve_run_profile(&run, context.backend).await?,
    };
    refuse_delivery(&resolved)?;
    refuse_script_effect(&resolved)?;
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

fn selection(
    graph: Option<PathBuf>,
    runtime_plan: Option<&PathBuf>,
    profile: &Option<ProfileReference>,
) -> RunSelection {
    match (graph, runtime_plan) {
        (Some(graph), Some(runtime)) => RunSelection::Inline {
            graph: RunGraph::File(graph),
            runtime: RunRuntime::Exact(runtime.clone()),
        },
        _ => RunSelection::Profile(profile.clone()),
    }
}

fn require_local(reference: Option<&ProfileReference>) -> Result<(), NativeV2CliError> {
    match reference {
        Some(ProfileReference {
            qualifier: Some(ProfileQualifier::User | ProfileQualifier::Org),
            name,
        }) => Err(NativeV2CliError::Usage(format!(
            "benchmark runs are local and cannot use the target profile {name}; name a local \
             profile in the scenario's `profile`"
        ))),
        _ => Ok(()),
    }
}

async fn replaced_runtime(
    reference: Option<&ProfileReference>,
    plan: PathBuf,
) -> Result<ResolvedRunProfile, NativeV2CliError> {
    let runtime = definition::read::<RuntimePlan>("runtime config", &plan)?;
    let profile = LocalRunProfileStore::production()?
        .expanded_with_runtime(reference.map(|reference| &reference.name), Some(runtime))?
        .ok_or_else(|| profile_not_found(reference))?;
    validate_profile(&profile.graph, &profile.runtime).await?;
    Ok(from_profile(profile, None))
}

/// A repeated run must not publish anything, and removing the node would measure another graph.
fn refuse_delivery(resolved: &ResolvedRunProfile) -> Result<(), NativeV2CliError> {
    let Some(node) = delivery_node(&resolved.graph.root) else {
        return Ok(());
    };
    Err(NativeV2CliError::Usage(format!(
        "node {node:?} in the graph{origin} delivers to a repository, comment or issue, which a \
         benchmark run must not do; select a profile or a graph without delivery with `profile` \
         or `graph` in the scenario",
        node = node.as_str(),
        origin = origin(resolved)
    )))
}

/// The effect journal is shared by all local runs. A benchmark would act on the external system
/// and leave a receipt that later runs replay instead of doing their work.
fn refuse_script_effect(resolved: &ResolvedRunProfile) -> Result<(), NativeV2CliError> {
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
    Err(NativeV2CliError::Usage(format!(
        "the script of node {node:?} in the graph{origin} declares an external `effect`, which a \
         repeated benchmark run would really perform and record in your effect journal; select a \
         `graph`, `profile` or `runtimePlan` without it in the scenario",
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
