//! What grades the result of a benchmark: its configuration, and everything that can be checked
//! about it before a long run. The execution is in [`perform`].
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use openengine_cluster_protocol::{
    EnumLabel, FieldName, GraphNode, GraphSpec, PayloadType, RecordField, RunResumeRuntime,
    RunTitle, ScriptCommand, SourceRevisionId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::conditions::Conditions;
use super::delivery::DeliveryLevel;
use super::grading::GradingConditions;
use super::local_run::identify_source;
use super::place::Place;
use crate::execution::platform::find_executable;
use crate::native_v2_candidate::script_environment;
use crate::native_v2_capsule::provider_process::{LocalHarnessEnvironment, current_process_environment};
use crate::native_v2_cli::execution::{
    BenchmarkSubmission, BenchmarkWork, CliExecutionContext, prepare_benchmark,
};
use crate::native_v2_cli::support::invalid;
use crate::native_v2_cli::{
    NativeV2CliBackend, NativeV2CliError, PreparedRunRequest, RunGraph, RunRuntime,
};
use crate::native_v2_local::{capture_local_native_environment, check_lane_executables};

#[path = "grader/perform.rs"]
mod perform;
pub(super) use perform::Subject;

const FINDINGS: &str = "findings";
const SEVERITY: &str = "severity";
const SEVERITIES: [&str; 3] = ["high", "medium", "low"];

/// The `grader` of a scenario, and the content of a file for `--grader`.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case", tag = "kind")]
pub(super) enum Grader {
    /// Passes when the command ends with exit code 0.
    Check { command: ScriptCommand },
    /// Counts the findings of a run of its own. Both paths are relative to the checkout root.
    Review {
        graph: PathBuf,
        #[serde(rename = "runtimePlan")]
        runtime_plan: PathBuf,
    },
}

/// A grader with its definitions, or with the files to read them from.
#[derive(Clone)]
pub(super) enum Configuration {
    Check(ScriptCommand),
    Review {
        graph: RunGraph,
        runtime: RunRuntime,
    },
}

impl Configuration {
    pub(super) fn named(grader: Grader, root: &Path) -> Self {
        match grader {
            Grader::Check { command } => Self::Check(command),
            Grader::Review {
                graph,
                runtime_plan,
            } => Self::Review {
                graph: RunGraph::File(root.join(graph)),
                runtime: RunRuntime::Exact(root.join(runtime_plan)),
            },
        }
    }

    pub(super) fn recorded(conditions: &GradingConditions) -> Self {
        match conditions {
            GradingConditions::Check(check) => Self::Check(check.command.clone()),
            GradingConditions::Review(review) => {
                let (graph, plan) = review.definitions();
                let runtime = RunResumeRuntime::Exact {
                    runtime: plan.clone(),
                };
                Self::Review {
                    graph: RunGraph::Parsed(Box::new(graph.clone())),
                    runtime: RunRuntime::Parsed(Box::new(runtime)),
                }
            }
        }
    }
}

pub(super) struct GraderRequest<'a> {
    pub(super) place: &'a Place,
    /// Name of the scenario.
    pub(super) scenario: &'a str,
    pub(super) start: &'a SourceRevisionId,
    /// Input of the measured run. A check does not get it.
    pub(super) input: Value,
    pub(super) configuration: Configuration,
    /// Tells in messages where the grader comes from.
    pub(super) origin: &'a str,
}

/// A grader that passed all checks. Later changes to its files have no effect on it.
pub(super) enum PreparedGrader {
    Check(PreparedCheck),
    Review(Box<PreparedReview>),
}

pub(super) struct PreparedCheck {
    command: ScriptCommand,
    environment: BTreeMap<String, String>,
}

pub(super) struct PreparedReview {
    request: PreparedRunRequest,
    /// Without the facts that only the controller of a run knows.
    planned: Conditions,
    input: Value,
}

impl PreparedGrader {
    pub(super) async fn prepare<B: NativeV2CliBackend>(
        request: GraderRequest<'_>,
        context: &CliExecutionContext<'_, B>,
    ) -> Result<Self, NativeV2CliError> {
        let origin = request.origin;
        let prepared = match request.configuration.clone() {
            Configuration::Check(command) => {
                PreparedCheck::prepare(command, &request.place.root).map(Self::Check)
            }
            Configuration::Review { graph, runtime } => {
                let work = BenchmarkWork::Grader { graph, runtime };
                PreparedReview::prepare(request, work, context)
                    .await
                    .map(|review| Self::Review(Box::new(review)))
            }
        };
        prepared.map_err(|error| invalid(&format!("cannot use {origin}: {error}")))
    }
}

impl PreparedCheck {
    fn prepare(command: ScriptCommand, root: &Path) -> Result<Self, NativeV2CliError> {
        let captured = LocalHarnessEnvironment::new(current_process_environment());
        let environment = script_environment(&captured);
        let program = &command.as_slice()[0];
        // The measured run may create a program that is named by its path in the checkout.
        let in_checkout =
            program.contains(std::path::is_separator) && !Path::new(program).is_absolute();
        if !in_checkout && find_executable(program, &environment, root).is_none() {
            return Err(invalid(&format!(
                "the executable {program:?} of its `command` was not found; install it, check your \
                 PATH, or change `command`. Shell syntax needs a shell: [\"sh\", \"-c\", \"...\"]"
            )));
        }
        Ok(Self {
            command,
            environment,
        })
    }
}

impl PreparedReview {
    async fn prepare<B: NativeV2CliBackend>(
        grader: GraderRequest<'_>,
        work: BenchmarkWork,
        context: &CliExecutionContext<'_, B>,
    ) -> Result<Self, NativeV2CliError> {
        let unusable = |error: &dyn std::fmt::Display| invalid(&error.to_string());
        let GraderRequest {
            place,
            scenario,
            start,
            input,
            ..
        } = grader;
        let submission = BenchmarkSubmission {
            title: RunTitle::new(format!("Grade benchmark {scenario}"))
                .map_err(|error| unusable(&error))?,
            // The commit of the result is not known yet. Any commit has the same type.
            input: review_input(&input, start, start),
            work,
        };
        let mut request =
            prepare_benchmark(submission, context)
                .await
                .map_err(|error| match error {
                    NativeV2CliError::InitialInput(error) => invalid(&format!(
                        "its graph does not accept the input of a grader: {error}; declare \
                     `initialInput` as a record with exactly the required fields `input`, with the \
                     type of the scenario's input, and the strings `startCommit` and `resultCommit`"
                    )),
                    error => error,
                })?;
        check_output(&request.intent.graph)?;
        let environment =
            capture_local_native_environment(&place.directory).map_err(|error| unusable(&error))?;
        check_lane_executables(&request.intent.runtime, &environment, &place.root)
            .map_err(|error| unusable(&error))?;
        identify_source(&mut request, &place.root, start)?;
        Ok(Self {
            planned: Conditions::planned(&request.intent, DeliveryLevel::Local)?,
            request,
            input,
        })
    }

    /// The prepared run for the commit that holds the result.
    fn request_for(
        &self,
        start: &SourceRevisionId,
        result: &SourceRevisionId,
    ) -> PreparedRunRequest {
        let mut request = self.request.clone();
        request.intent.initial_input = review_input(&self.input, start, result);
        request
    }
}

/// All that a review learns about the benchmark. The reference commit is left out on purpose: the
/// graph is to judge the result and not its likeness to one solution.
fn review_input(input: &Value, start: &SourceRevisionId, result: &SourceRevisionId) -> Value {
    json!({ "input": input, "startCommit": start, "resultCommit": result })
}

/// Every way to succeed must give findings that can be counted, or a long benchmark could end at a
/// grader that says nothing.
fn check_output(graph: &GraphSpec) -> Result<(), NativeV2CliError> {
    const CONTRACT: &str = "the output of a grader is a record with a required array `findings`, \
                            whose items are records with a required enum `severity` that has only \
                            the labels `high`, `medium` and `low`; change its `graph`";
    let mut outputs = Vec::new();
    collect_outputs(&graph.root, &mut outputs);
    if outputs.is_empty() {
        return Err(invalid(&format!(
            "its graph has no `succeed` node; {CONTRACT}"
        )));
    }
    match outputs.iter().find(|(_, output)| !has_findings(output)) {
        None => Ok(()),
        Some((node, _)) => Err(invalid(&format!(
            "node {node:?} in its graph succeeds with another output; {CONTRACT}"
        ))),
    }
}

fn collect_outputs<'a>(node: &'a GraphNode, outputs: &mut Vec<(&'a str, &'a PayloadType)>) {
    if let GraphNode::Succeed(succeed) = node {
        outputs.push((succeed.name.as_str(), &succeed.output));
    }
    for child in openengine_cluster_server::graph_verifier::graph_node_children(node) {
        collect_outputs(child, outputs);
    }
}

fn has_findings(output: &PayloadType) -> bool {
    let Some(PayloadType::Array { items }) = required_field(output, FINDINGS) else {
        return false;
    };
    let Some(PayloadType::Enum { values }) = required_field(items, SEVERITY) else {
        return false;
    };
    values
        .values()
        .iter()
        .map(EnumLabel::as_str)
        .all(|label| SEVERITIES.contains(&label))
}

fn required_field<'a>(record: &'a PayloadType, name: &str) -> Option<&'a PayloadType> {
    let PayloadType::Record { fields } = record else {
        return None;
    };
    let matches = |(field, _): &(&FieldName, &RecordField)| field.as_str() == name;
    let (_, field) = fields.iter().find(matches)?;
    field.required.then_some(&field.value_type)
}

#[cfg(test)]
#[path = "grader/tests.rs"]
mod tests;
