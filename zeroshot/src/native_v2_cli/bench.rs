//! Benchmark scenarios of the invoking checkout: repeatable tasks taken from historic commits.
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use openengine_cluster_protocol::SourceRevisionId;
use serde::Serialize;
use serde_json::{Value, json};

use super::NativeV2CliError;
use super::support::{cleanup_temporary, invalid};

#[path = "bench/git.rs"]
mod git;
#[path = "bench/scenario.rs"]
mod scenario;

use scenario::{LoadError, Scenario};

/// Checkout-relative folder of the scenario files.
const SCENARIO_FOLDER: &str = ".zeroshot/benchmarks";

#[derive(Clone, Debug, Eq, PartialEq, clap::Subcommand)]
pub enum BenchCommand {
    /// Create a benchmark scenario from a commit of this checkout.
    ///
    /// Writes .zeroshot/benchmarks/NAME.json below the root of the invoking Git checkout and prints
    /// its name, path, repository and commits as JSON. The scenario holds the commit as reference,
    /// its parent as start commit and the run input. For a merge commit the first parent is the
    /// start commit. The repository is the credential-free URL of the branch's upstream remote, or
    /// of the only usable remote. If neither exists, the scenario has no repository and the output
    /// shows null. An existing scenario is never overwritten. No credentials, controller or
    /// network access are needed.
    Add {
        /// Commit to replay. Abbreviated hashes work; the scenario stores the full hash.
        #[arg(long, value_name = "SHA")]
        from_commit: String,
        /// Scenario name: 1-64 letters, digits, `_` or `-`, starting with a letter or digit.
        /// Defaults to `commit-` and the first 12 characters of the commit hash.
        #[arg(long, value_name = "NAME", value_parser = scenario::parse_name)]
        name: Option<String>,
        /// JSON file whose content becomes the run input. Defaults to the full commit message as
        /// {"task": "MESSAGE"}, the input of the built-in templates.
        #[arg(long, value_name = "FILE")]
        input: Option<PathBuf>,
    },
    /// List the benchmark scenarios of this checkout with name, start commit and validity.
    ///
    /// Reads .zeroshot/benchmarks/*.json below the root of the invoking Git checkout and prints
    /// JSON sorted by name. An invalid scenario carries its problem and how to fix it; it does not
    /// hide the others or fail the command.
    List,
}

pub(super) async fn execute(command: &BenchCommand) -> Result<Value, NativeV2CliError> {
    let directory = std::env::current_dir().map_err(|error| {
        invalid(&format!(
            "could not read the current folder: {error}; change to an existing folder and retry"
        ))
    })?;
    let root = git::checkout_root(&directory).await?;
    match command {
        BenchCommand::Add {
            from_commit,
            name,
            input,
        } => {
            let request = AddRequest {
                commit: from_commit,
                name: name.as_deref(),
                input: input.as_deref(),
            };
            add(&root, request).await
        }
        BenchCommand::List => list(&root).await,
    }
}

struct AddRequest<'a> {
    commit: &'a str,
    name: Option<&'a str>,
    input: Option<&'a Path>,
}

async fn add(root: &Path, request: AddRequest<'_>) -> Result<Value, NativeV2CliError> {
    let reference = git::resolve_commit(root, request.commit)
        .await?
        .ok_or_else(|| {
            invalid(&format!(
                "{:?} does not name one commit in this repository; check the hash, or fetch the \
                 missing history (for example `git fetch --unshallow` in a shallow clone)",
                request.commit
            ))
        })?;
    let start = git::resolve_commit(root, &format!("{reference}^1"))
        .await?
        .ok_or_else(|| {
            invalid(&format!(
                "commit {reference} has no parent here to start from; choose a commit with a \
                 parent, or fetch the full history with `git fetch --unshallow` if this is a \
                 shallow clone"
            ))
        })?;
    let input = match request.input {
        Some(path) => super::execution::read_json("input", path)?,
        None => json!({ "task": git::commit_message(root, &reference).await? }),
    };
    let repository = crate::native_v2_local::local_checkout_remote(root);
    let name = request.name.map_or_else(
        || format!("commit-{}", &reference.as_str()[..12]),
        str::to_owned,
    );
    let scenario = Scenario::from_commit(scenario::CommitScenario {
        repository: repository.clone(),
        start_commit: start.clone(),
        reference_commit: reference.clone(),
        input,
    });
    let path = root.join(SCENARIO_FOLDER).join(format!("{name}.json"));
    create(&path, &scenario)?;
    Ok(json!({
        "name": name,
        "path": path,
        "repository": repository,
        "startCommit": start,
        "referenceCommit": reference,
    }))
}

/// Creates the file or fails; an existing scenario is never replaced.
fn create(path: &Path, scenario: &Scenario) -> Result<(), NativeV2CliError> {
    let mut contents = serde_json::to_vec_pretty(scenario)?;
    contents.push(b'\n');
    let failed = |error: std::io::Error| {
        invalid(&format!(
            "could not write scenario {}: {error}; check the folder's permissions and free space",
            path.display()
        ))
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == ErrorKind::AlreadyExists {
                invalid(&format!(
                    "scenario {} already exists; choose another --name or delete the file",
                    path.display()
                ))
            } else {
                failed(error)
            }
        })?;
    let written = file.write_all(&contents).and_then(|()| file.sync_all());
    drop(file);
    cleanup_temporary(written.map_err(failed), path)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListedScenario {
    name: String,
    start_commit: Option<SourceRevisionId>,
    valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
}

async fn list(root: &Path) -> Result<Value, NativeV2CliError> {
    let mut scenarios = Vec::new();
    for path in scenario_files(&root.join(SCENARIO_FOLDER))? {
        let (start_commit, problem) = match scenario::load(root, &path).await {
            Ok(scenario) => (Some(scenario.start_commit), None),
            Err(LoadError::Invalid(problem)) => {
                (scenario::stated_start_commit(&path), Some(problem))
            }
            Err(LoadError::Command(error)) => return Err(error),
        };
        scenarios.push(ListedScenario {
            name: scenario::name(&path),
            start_commit,
            valid: problem.is_none(),
            problem,
        });
    }
    scenarios.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(json!({ "scenarios": scenarios }))
}

fn scenario_files(folder: &Path) -> Result<Vec<PathBuf>, NativeV2CliError> {
    let failed = |error: std::io::Error| {
        invalid(&format!(
            "could not read scenario folder {}: {error}; check that it is a readable folder",
            folder.display()
        ))
    };
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(failed)?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.map_err(failed)?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            files.push(path);
        }
    }
    Ok(files)
}
