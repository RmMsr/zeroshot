//! Benchmark scenarios of the invoking checkout: repeatable tasks taken from historic commits,
//! their measured runs, the grading of the results and the comparison of the samples.
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use openengine_cluster_protocol::SourceRevisionId;
use serde::Serialize;
use serde_json::{Value, json};

use super::NativeV2CliError;
use super::support::{cleanup_temporary, invalid};

#[path = "bench/checkout.rs"]
mod checkout;
#[path = "bench/compare.rs"]
mod compare;
#[path = "bench/conditions.rs"]
mod conditions;
#[path = "bench/delivery.rs"]
mod delivery;
#[path = "bench/digest.rs"]
mod digest;
#[path = "bench/git.rs"]
mod git;
#[path = "bench/grade.rs"]
mod grade;
#[path = "bench/grader.rs"]
mod grader;
#[path = "bench/grading.rs"]
mod grading;
#[path = "bench/history.rs"]
mod history;
#[path = "bench/host.rs"]
mod host;
#[path = "bench/local_run.rs"]
mod local_run;
#[path = "bench/measurements.rs"]
mod measurements;
#[path = "bench/parts.rs"]
mod parts;
#[path = "bench/place.rs"]
mod place;
#[path = "bench/progress.rs"]
mod progress;
#[path = "bench/run.rs"]
mod run;
#[path = "bench/sample.rs"]
mod sample;
#[path = "bench/scenario.rs"]
mod scenario;
#[path = "bench/terminal.rs"]
mod terminal;
#[cfg(test)]
#[path = "bench/test_support.rs"]
mod test_support;
#[path = "bench/text.rs"]
mod text;
#[path = "bench/workflow.rs"]
mod workflow;

pub use compare::BenchCompareArgs;
pub use grade::BenchGradeArgs;
pub(super) use grade::grade;
pub use history::BenchHistoryArgs;
pub use run::BenchRunArgs;
pub(super) use run::run;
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
    AddScenario {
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
    /// Run a benchmark scenario locally, measure it and store the sample.
    ///
    /// Runs the task of .zeroshot/benchmarks/SCENARIO.json with your default profile, or with the
    /// profile, graph or runtime plan named in the scenario. The run works in a temporary checkout
    /// that holds the start commit and its history: no later commit, tag, remote or uncommitted
    /// file of your repository. Your files, index, current branch and Git configuration stay
    /// unchanged. A graph that delivers to a repository, comment or issue, or a script with a
    /// declared external effect, is refused before anything starts.
    ///
    /// --profile, --runtime-config and --uniform-runtime-config select another workflow for this
    /// command only. An option wins over the scenario's field that it replaces. --profile replaces
    /// graph and runtime plan together, a runtime option only the plan, also that of --profile.
    /// If the scenario names a runtime plan without a graph, --profile is rejected, because it is
    /// unclear which plan is meant. Only --runtime-config with the full plan to use resolves this;
    /// --uniform-runtime-config does not, because it changes only the agents of a plan. The two runtime
    /// options exclude each other. All three options need --experiment, because a sample without it
    /// counts as normal behavior of the project in later comparisons. The grader keeps its own graph
    /// and runtime plan.
    ///
    /// The final files become one commit on the start commit, on the new local branch
    /// zeroshot-bench/SCENARIO/SAMPLE-ID. The sample and a patch of the same change are stored in
    /// benchmarks/SCENARIO/SAMPLE-ID of the Zeroshot state folder.
    ///
    /// Streams newline-delimited JSON (NDJSON) to stdout, one object per line, as events happen. A
    /// line with `event` set to `stage_started` reports the start of the `stage` `warmup`, `measured`,
    /// `delivery` or `grading`. The measured run writes the same lines as a foreground
    /// `zeroshot run`: first its `runId`, then its status events. The lines of the warm-up run and of
    /// a review grader have the additional field `stage`. The last line holds the `path` and the
    /// `sample`: starting conditions, host, outcome, wall time, token usage, loop retries, delivery
    /// and gradings. It is written whenever a sample was stored. Warnings, errors and the output of a
    /// check command are written to stderr.
    ///
    /// If the scenario names a `grader`, it grades the result after the delivery in a clean checkout
    /// of its own: a command that passes or fails, or a review that counts findings. A command runs
    /// code that the agents wrote, on this machine and without a time limit. The grader is checked
    /// before anything starts, and its time and tokens are not part of the measurements. The result of
    /// a failed run is graded as well, that of a warm-up never.
    ///
    /// Without --push or --allow-pr no remote is contacted and the result stays on this machine.
    /// Both use the remote and push URL that `git push` uses for the current branch, and stop if that
    /// URL is unusable. If neither a push setting nor the branch names a remote, they use the only
    /// remote and stop if there are several. They never use the repository named in the scenario. The
    /// remote, your login and its permission to push are checked before anything starts. The result
    /// of a failed run is delivered as well, that of a warm-up never. A pushed branch may start the CI
    /// of the remote repository.
    ///
    /// The exit code is 0 once the complete sample is stored, its result delivered as requested and
    /// graded, also when the run itself or the check failed or findings exist: these are results. Any
    /// other exit code means that there is no complete sample, or that the delivery or the grading
    /// failed; then the sample and the local branch are stored. Ctrl-C stops the measured run and
    /// stores its sample without delivering or grading it, with exit code 0; before that run it stores
    /// nothing, and during the grading it stops the grader and the exit code is not 0. A run that
    /// changed nothing gets no pull request, also with exit code 0. Read `delivery` in the sample for
    /// what was delivered.
    Run(BenchRunArgs),
    /// Grade the result of a stored benchmark sample.
    ///
    /// Applies the stored patch of SAMPLE to its start commit in a clean temporary checkout, runs a
    /// grader there and adds the grading to the sample. Earlier gradings stay, and so do all
    /// measurements of the sample. Run it inside a checkout of the measured repository, which stays
    /// unchanged. No remote is contacted, except by the grader itself.
    ///
    /// A grader is a check command, which passes with exit code 0, or a review with its own graph and
    /// runtime plan, whose findings are counted as high, medium and low. A command runs code that the
    /// agents wrote, on this machine and without a time limit. By default the grader is the one that
    /// the sample's scenario file names now. A review needs that file in any case, with an unchanged
    /// task, because a sample does not store the input of its run.
    ///
    /// Prints one JSON document with the path and ID of the sample and the new grading. With --like it
    /// also holds `differences`: every part of the recorded configuration, such as the version of a
    /// harness, that differs now or whose equality cannot be confirmed. Progress and the output of a
    /// check command are written to stderr.
    ///
    /// The exit code is 0 for a completed grading, also when the check failed, findings exist or parts
    /// differ. Any other exit code means that the grader gave no result. If it had started, for example
    /// before Ctrl-C, the grading is stored as `not_graded` with the reason.
    Grade(BenchGradeArgs),
    /// List the stored samples of a scenario over time, all or those of an experiment or tag.
    ///
    /// Shows the samples of the scenario in the Zeroshot state folder, oldest first: start time, ID,
    /// role, experiment, tags, outcome, measurements and gradings. An unknown measurement is `null`, or
    /// `unknown` with --as-text, and never zero. Nothing is run, changed or created, and no remote is
    /// contacted.
    ///
    /// Without a filter every sample is listed. --experiment lists only the samples of that experiment,
    /// --tag only those that carry that tag. Both must match exactly; together they list the samples
    /// that match both.
    ///
    /// Marks each point where the starting conditions changed, with the parts that changed, and each
    /// point where the scenario itself became another task. Each part is compared with its last known
    /// value, which can come from an older sample than the one before. A part whose value is unknown on
    /// one side is listed apart, because it may be equal, and so is an effort that is left to the
    /// harness when that harness, its version or the model may have changed; if there are only such
    /// parts, the conditions may have changed. A sample from an earlier version of Zeroshot can have
    /// unknown conditions, which is no change. With a filter, only the listed samples are compared with
    /// each other.
    ///
    /// Prints one JSON document with the exact values, or with --as-text the human-readable history with
    /// rounded values. The scenario file is needed only when there is no sample. A record that this
    /// version cannot read is skipped, also with a filter: it is listed in `unreadable` of the document,
    /// or named on stderr with --as-text.
    ///
    /// The exit code is 0, also when there is no sample yet or none matches the filter.
    History(BenchHistoryArgs),
    /// Compare the samples of an experiment, or the newest baseline sample, with the recent baseline.
    ///
    /// The baseline is all baseline samples of the last 7 days that solved the task which the scenario
    /// file has now; --window changes the days. Experiments are never part of it. With --experiment, all
    /// samples of that experiment with the same task are compared with it, however old they are. Without
    /// it, the newest baseline sample is compared with the baseline samples before it, which shows drift.
    ///
    /// Shows for each measurement the median, the majority range and the full range of both sides, and the
    /// difference between the medians, absolute and relative to the baseline. The majority range is the
    /// shortest one that holds at least 75% of the known values; no value is removed as an outlier. Unknown
    /// values are left out and never count as zero. A note names a side whose values form two groups, and
    /// fewer than three samples on a side give a warning, not an error. The comparison also names the
    /// starting conditions, tags and host values that differ or cannot be confirmed as equal, and compares
    /// gradings of the same grader configuration.
    ///
    /// When the window holds no baseline sample, the baseline is stale. The command then compares
    /// nothing and names the ways out: a new `zeroshot bench run`, or a longer window if it would hold
    /// enough samples, which is one for an experiment and two for drift. Nothing is run, changed or
    /// created, and no remote is contacted.
    ///
    /// Prints one JSON document with the exact values, or with --as-text the human-readable comparison
    /// with rounded values. The text form is a card that draws medians, ranges and differences of time,
    /// tokens and cost on fixed scales. It adapts to the width of a terminal and uses colour only there,
    /// unless NO_COLOR is set. The single value of each sample is only in the JSON document. A record that
    /// this version cannot read is skipped: it is listed in `unreadable` of the document, or named on stderr
    /// with --as-text.
    ///
    /// The exit code is 0 for every comparison, whatever it shows. Any other exit code means that there
    /// was nothing to compare; then stdout is empty and stderr has the reason.
    Compare(BenchCompareArgs),
}

/// What a command that needs no backend prints.
pub(super) enum Answer {
    Json(Value),
    Text(String),
}

impl Answer {
    /// Both forms come from the same `result`.
    fn new<T: Serialize>(
        json: bool,
        result: &T,
        text: impl FnOnce(&T) -> String,
    ) -> Result<Self, NativeV2CliError> {
        if json {
            Ok(Self::Json(serde_json::to_value(result)?))
        } else {
            Ok(Self::Text(text(result)))
        }
    }
}

async fn invoking_checkout() -> Result<PathBuf, NativeV2CliError> {
    git::checkout_root(&current_directory()?).await
}

fn current_directory() -> Result<PathBuf, NativeV2CliError> {
    std::env::current_dir().map_err(|error| {
        invalid(&format!(
            "could not read the current folder: {error}; change to an existing folder and retry"
        ))
    })
}

/// Executes the commands that need no backend. `None` leaves the command to [`run`] or
/// [`grade`]. `is_terminal` tells whether the answer is written to a terminal on stdout.
pub(super) async fn execute(
    command: &BenchCommand,
    is_terminal: bool,
) -> Result<Option<Answer>, NativeV2CliError> {
    match command {
        BenchCommand::AddScenario {
            from_commit,
            name,
            input,
        } => {
            let request = AddRequest {
                commit: from_commit,
                name: name.as_deref(),
                input: input.as_deref(),
            };
            let added = add(&invoking_checkout().await?, request).await?;
            Ok(Some(Answer::Json(added)))
        }
        BenchCommand::List => {
            let listed = list(&invoking_checkout().await?).await?;
            Ok(Some(Answer::Json(listed)))
        }
        BenchCommand::History(arguments) => history::execute(arguments).await.map(Some),
        BenchCommand::Compare(arguments) => {
            compare::execute(arguments, is_terminal).await.map(Some)
        }
        BenchCommand::Run(_) | BenchCommand::Grade(_) => Ok(None),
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
