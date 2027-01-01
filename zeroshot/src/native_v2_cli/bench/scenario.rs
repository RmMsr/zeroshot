//! The versioned scenario file. Every command loads it through [`load`].
use std::path::{Component, Path, PathBuf};

use openengine_cluster_protocol::{
    GitRemoteUrl, GraphSpec, RuntimePlan, Sha256Digest, SourceRevisionId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::{NativeV2CliError, ProfileReference, definition, execution, parser};
use super::digest::sorted_digest;
use super::git;
use super::grader::Grader;
use crate::native_v2_cli::execution::WorkflowSource;

const SCHEMA: &str = "zeroshot.benchmark-scenario/v1";
const FILE_KIND: &str = "benchmark scenario";
const GRADER_KIND: &str = "benchmark grader";
const GRADER_HINT: &str = "use {\"kind\": \"check\", \"command\": [\"EXECUTABLE\", \"ARGUMENT\"]} with at \
                           most 128 entries, or {\"kind\": \"review\", \"graph\": \"PATH\", \
                           \"runtimePlan\": \"PATH\"}";
/// Leads the names of the fields of a scenario's grader.
pub(super) const GRADER_FIELD: &str = "grader.";
const UNKNOWN_FIELD_HINT: &str = "remove the field or correct its spelling";
/// How to get a start commit that this repository does not have.
pub(super) const FETCH_HINT: &str = "fetch the missing history (`git fetch --unshallow` in a \
                                     shallow clone, or fetch the branch that contains it)";
const MAX_NAME_BYTES: usize = 64;

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Scenario {
    schema: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repository: Option<GitRemoteUrl>,
    pub(super) start_commit: SourceRevisionId,
    /// Absent when the scenario does not replay a historic change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reference_commit: Option<SourceRevisionId>,
    pub(super) input: Value,
    /// Graph JSON file, relative to the checkout root. Excludes `profile`, needs `runtime_plan`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    graph: Option<PathBuf>,
    /// `[SCOPE:]NAME` as in `run --profile`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<String>,
    /// Exact runtime plan JSON file, relative to the checkout root. Without `graph` it replaces
    /// the runtime plan saved with the named or default profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runtime_plan: Option<PathBuf>,
    /// Grades the result of every measured run. It takes no part in the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) grader: Option<Grader>,
}

pub(super) struct CommitScenario {
    pub(super) repository: Option<GitRemoteUrl>,
    pub(super) start_commit: SourceRevisionId,
    pub(super) reference_commit: SourceRevisionId,
    pub(super) input: Value,
}

impl Scenario {
    pub(super) fn from_commit(commit: CommitScenario) -> Self {
        Self {
            schema: SCHEMA.to_owned(),
            repository: commit.repository,
            start_commit: commit.start_commit,
            reference_commit: Some(commit.reference_commit),
            input: commit.input,
            graph: None,
            profile: None,
            runtime_plan: None,
            grader: None,
        }
    }

    /// Identifies the task: samples of scenarios with the same digest solved the same problem.
    ///
    /// The digest covers schema, repository, start commit, reference commit and input, serialized
    /// with sorted keys. It leaves out `graph`, `profile` and `runtimePlan` on purpose: they select
    /// how the task is solved, so an experiment with another graph stays comparable with its
    /// baseline. `grader` is left out too: it judges the result and does not define the task.
    pub(super) fn digest(&self) -> Result<Sha256Digest, NativeV2CliError> {
        let task = json!({
            "schema": self.schema,
            "repository": self.repository,
            "startCommit": self.start_commit,
            "referenceCommit": self.reference_commit,
            "input": self.input,
        });
        sorted_digest(&task)
    }

    fn profile(&self) -> Result<Option<ProfileReference>, NativeV2CliError> {
        self.profile
            .clone()
            .map(parser::parse_profile_reference)
            .transpose()
    }

    /// The workflow that the scenario selects, with the paths in the checkout at `root` as [`load`]
    /// checked them.
    pub(super) fn workflow(&self, root: &Path) -> Result<WorkflowSource, NativeV2CliError> {
        let runtime_plan = self.runtime_plan.as_ref().map(|path| root.join(path));
        Ok(match (&self.graph, runtime_plan) {
            (Some(graph), Some(runtime_plan)) => WorkflowSource::Graph {
                graph: root.join(graph),
                runtime_plan,
            },
            (_, runtime_plan) => WorkflowSource::Profile {
                reference: self.profile()?,
                runtime_plan,
            },
        })
    }
}

pub(super) enum LoadError {
    /// This scenario is unusable; the message says why and how to fix it.
    Invalid(String),
    /// Git could not run, which says nothing about the scenario.
    Command(NativeV2CliError),
}

fn rejected(problem: impl std::fmt::Display, hint: &str) -> LoadError {
    LoadError::Invalid(format!("{problem}; {hint}"))
}

pub(super) fn parse_name(value: &str) -> Result<String, String> {
    let mut bytes = value.bytes();
    let valid = value.len() <= MAX_NAME_BYTES
        && bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
    valid.then(|| value.to_owned()).ok_or_else(|| {
        format!(
            "a scenario name has 1-{MAX_NAME_BYTES} letters, digits, `_` or `-` and starts with a \
             letter or digit"
        )
    })
}

pub(super) fn name(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Reads and validates one scenario file of the checkout at `root`.
pub(super) async fn load(root: &Path, path: &Path) -> Result<Scenario, LoadError> {
    let name = name(path);
    parse_name(&name).map_err(|rule| {
        rejected(
            format!("invalid scenario name {name:?}"),
            &format!("rename the file: {rule}"),
        )
    })?;
    let scenario = read(path)?;
    check_selection(&scenario)?;
    check_files(root, &scenario)?;
    check_start_commit(root, &scenario.start_commit).await?;
    Ok(scenario)
}

/// Start commit named by a file that [`load`] rejected, when it can still be read.
pub(super) fn stated_start_commit(path: &Path) -> Option<SourceRevisionId> {
    let document: Value = execution::read_json(FILE_KIND, path).ok()?;
    SourceRevisionId::new(document.get("startCommit")?.as_str()?).ok()
}

/// Decodes the file without checking what it names.
pub(super) fn read(path: &Path) -> Result<Scenario, LoadError> {
    let document: Value = execution::read_json(FILE_KIND, path).map_err(|error| {
        rejected(
            error,
            "correct the file, or recreate the scenario with `zeroshot bench add-scenario`",
        )
    })?;
    // Another version may have other fields, so its version is reported before any of them.
    let schema = document.get("schema");
    if schema.and_then(Value::as_str) != Some(SCHEMA) {
        let found = schema.map_or_else(|| "none".to_owned(), Value::to_string);
        return Err(rejected(
            format!("unsupported scenario schema version: expected {SCHEMA:?}, found {found}"),
            "update with `zeroshot update`, or recreate the scenario with `zeroshot bench add-scenario`",
        ));
    }
    definition::read(FILE_KIND, path).map_err(|error| {
        let hint = if has_issue(&error, |issue| issue.message.starts_with("unknown field")) {
            UNKNOWN_FIELD_HINT
        } else if has_issue(&error, |issue| {
            issue.path.first().is_some_and(|field| field == "grader")
        }) {
            GRADER_HINT
        } else {
            "correct the named field, or recreate the scenario with `zeroshot bench add-scenario`"
        };
        rejected(error, hint)
    })
}

fn has_issue(
    error: &NativeV2CliError,
    matches: impl Fn(&definition::DefinitionIssue) -> bool,
) -> bool {
    matches!(error, NativeV2CliError::Definition(errors) if errors.issues.iter().any(matches))
}

/// Reads and validates a file that holds the same object as the scenario's `grader`.
pub(super) fn load_grader(root: &Path, path: &Path) -> Result<Grader, LoadError> {
    let grader = definition::read(GRADER_KIND, path).map_err(|error| {
        let unknown = has_issue(&error, |issue| issue.message.starts_with("unknown field"));
        let unreadable = matches!(error, NativeV2CliError::Read { .. });
        let hint = if unknown {
            UNKNOWN_FIELD_HINT
        } else if unreadable {
            "check the path given with --grader"
        } else {
            GRADER_HINT
        };
        rejected(error, hint)
    })?;
    check_grader(root, &grader, "")?;
    Ok(grader)
}

/// `parent` leads the names of the fields in messages.
pub(super) fn check_grader(root: &Path, grader: &Grader, parent: &str) -> Result<(), LoadError> {
    let Grader::Review {
        graph,
        runtime_plan,
    } = grader
    else {
        return Ok(());
    };
    let graph = checkout_file(root, &format!("{parent}graph"), graph)?;
    read_named::<GraphSpec>("grader graph", &graph)?;
    let plan = checkout_file(root, &format!("{parent}runtimePlan"), runtime_plan)?;
    read_named::<RuntimePlan>("grader runtime config", &plan)
}

fn check_selection(scenario: &Scenario) -> Result<(), LoadError> {
    if scenario.graph.is_some() && scenario.profile.is_some() {
        return Err(rejected(
            "`graph` and `profile` exclude each other",
            "remove one of the two fields",
        ));
    }
    if scenario.graph.is_some() && scenario.runtime_plan.is_none() {
        return Err(rejected(
            "`graph` has no default runtime and requires `runtimePlan`",
            "add `runtimePlan` with the path of an exact runtime plan JSON file",
        ));
    }
    scenario.profile().map(drop).map_err(|error| {
        rejected(
            format!("invalid `profile`: {error}"),
            "use [SCOPE:]NAME as in `zeroshot run --profile`",
        )
    })
}

fn check_files(root: &Path, scenario: &Scenario) -> Result<(), LoadError> {
    if let Some(path) = &scenario.graph {
        read_named::<GraphSpec>("graph", &checkout_file(root, "graph", path)?)?;
    }
    if let Some(path) = &scenario.runtime_plan {
        let path = checkout_file(root, "runtimePlan", path)?;
        read_named::<RuntimePlan>("runtime config", &path)?;
    }
    match &scenario.grader {
        Some(grader) => check_grader(root, grader, GRADER_FIELD),
        None => Ok(()),
    }
}

/// Path of a named file, which must not leave the checkout, not even through a symbolic link.
fn checkout_file(root: &Path, field: &str, path: &Path) -> Result<PathBuf, LoadError> {
    let inside = path
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    if !inside || path.as_os_str().is_empty() {
        return Err(rejected(
            format!("`{field}` must be a path inside the checkout, without `..`"),
            "use a path relative to the checkout root",
        ));
    }
    let path = root.join(path);
    // A file that does not resolve cannot be read either, and reading it reports the reason.
    let Ok(real) = std::fs::canonicalize(&path) else {
        return Ok(path);
    };
    if !std::fs::canonicalize(root).is_ok_and(|root| real.starts_with(root)) {
        return Err(rejected(
            format!("`{field}` leads outside the checkout through a symbolic link"),
            "store the file in the checkout and use a path relative to the checkout root",
        ));
    }
    Ok(path)
}

/// Decodes only. Admission, and whether a profile exists, belong to a run and its user.
fn read_named<T: serde::de::DeserializeOwned + JsonSchema>(
    kind: &'static str,
    path: &Path,
) -> Result<(), LoadError> {
    definition::read::<T>(kind, path)
        .map(drop)
        .map_err(|error| {
            rejected(
                error,
                "correct the file, or the path to it relative to the checkout root",
            )
        })
}

async fn check_start_commit(root: &Path, start: &SourceRevisionId) -> Result<(), LoadError> {
    let resolved =
        git::resolve_commit(root, start.as_str())
            .await
            .map_err(|error| match error {
                git::LookupError::Failed(problem) => LoadError::Invalid(problem),
                git::LookupError::Command(error) => LoadError::Command(error),
            })?;
    match resolved {
        Some(commit) if commit == *start => Ok(()),
        Some(commit) => Err(rejected(
            format!("`startCommit` {start} is not itself a commit hash, it leads to {commit}"),
            "store the commit hash, or recreate the scenario with `zeroshot bench add-scenario`",
        )),
        None => Err(rejected(
            format!("`startCommit` {start} is not a commit in this repository"),
            &format!("{FETCH_HINT}, or recreate the scenario with `zeroshot bench add-scenario`"),
        )),
    }
}

#[cfg(test)]
#[path = "scenario/tests.rs"]
mod tests;
