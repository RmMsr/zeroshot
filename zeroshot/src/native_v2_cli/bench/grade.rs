//! `bench grade`: another grading of a stored sample, and what `bench run` shares with it.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use openengine_cluster_protocol::SourceRevisionId;
use serde_json::{Value, json};

use super::git;
use super::grader::{Configuration, GraderRequest, PreparedGrader, Subject};
use super::grading::{Grading, GradingConditions, GradingResult};
use super::local_run::{Interrupt, Session};
use super::place::Place;
use super::progress::Progress;
use super::sample::{Sample, SampleFolder};
use super::scenario::{self, FETCH_HINT, GRADER_FIELD, LoadError, Scenario};
use crate::active_memory::hooks::native::shell_quote;
use crate::native_v2_cli::execution::CliExecutionContext;
use crate::native_v2_cli::support::invalid;
use crate::native_v2_cli::{CliOutcome, DetachSignal, NativeV2CliBackend, NativeV2CliError};

#[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
pub struct BenchGradeArgs {
    /// ID of the sample to grade: its `id`, which is also the name of its folder.
    #[arg(value_name = "SAMPLE", value_parser = parse_sample)]
    pub sample: String,
    /// JSON file with the grader to use, the same object as `grader` in a scenario. Its paths are
    /// relative to the root of the checkout. Defaults to the grader of the sample's scenario.
    #[arg(long, value_name = "FILE", conflicts_with = "like")]
    pub grader: Option<PathBuf>,
    /// Use the grader configuration recorded with the newest grading of this sample, and print what
    /// could not be matched exactly.
    #[arg(long, value_name = "OTHER-SAMPLE", value_parser = parse_sample)]
    pub like: Option<String>,
}

impl BenchGradeArgs {
    /// The options that select the grader, to be pasted into a shell. Without them the same command
    /// could use another grader.
    fn selection(&self) -> String {
        if let Some(file) = &self.grader {
            let name = file.to_string_lossy();
            let plain = |character: char| {
                character.is_ascii_alphanumeric()
                    || std::path::is_separator(character)
                    || "._-".contains(character)
            };
            if name.chars().all(plain) {
                return format!(" --grader {name}");
            }
            return format!(" --grader {}", shell_quote(file));
        }
        match &self.like {
            Some(other) => format!(" --like {other}"),
            None => String::new(),
        }
    }
}

/// Also keeps the ID from leading to another folder.
fn parse_sample(value: &str) -> Result<String, String> {
    uuid::Uuid::parse_str(value)
        .map(|id| id.to_string())
        .map_err(|_| "a sample ID is a UUID, as in the `id` of the sample".to_owned())
}

/// Creates the large future in a frame of its own. In the dispatcher it would take native stack from
/// every other command.
pub(in crate::native_v2_cli) fn grade<'a, B, S, W>(
    arguments: BenchGradeArgs,
    context: &'a CliExecutionContext<'_, B>,
    signal: &'a mut S,
    output: &'a mut W,
) -> Pin<Box<dyn Future<Output = Result<CliOutcome, NativeV2CliError>> + 'a>>
where
    B: NativeV2CliBackend,
    S: DetachSignal,
    W: Write,
{
    Box::pin(grade_sample(arguments, context, signal, output))
}

async fn grade_sample<B, S, W>(
    arguments: BenchGradeArgs,
    context: &CliExecutionContext<'_, B>,
    signal: &mut S,
    output: &mut W,
) -> Result<CliOutcome, NativeV2CliError>
where
    B: NativeV2CliBackend,
    S: DetachSignal,
    W: Write,
{
    let interrupt = Interrupt::new(
        signal,
        "interrupted before the grader started; nothing was stored",
    );
    let mut session = Session::new(context.backend, interrupt, Progress::text());
    let job = session.interrupt.or(prepare(&arguments, context)).await?;
    let subject = Subject {
        place: &job.place,
        sample: &job.sample.id,
        start: &job.sample.scenario.start_commit,
        patch: &job.folder.patch(),
        head: job.sample.head_commit.as_ref(),
    };
    let grading = job.grader.grade(&subject, &mut session).await?;
    job.folder
        .append(&grading)
        .map_err(|error| not_stored(&grading, &error))?;
    let mut answer = json!({
        "path": job.folder.path(),
        "sample": job.sample.id,
        "grading": grading,
    });
    if let Some(recorded) = &job.recorded {
        answer["differences"] = json!(recorded.differences(&grading.conditions)?);
    }
    serde_json::to_writer(&mut *output, &answer)?;
    writeln!(output)?;
    output.flush()?;
    match grading.result.problem() {
        None => Ok(CliOutcome::Finished),
        Some(problem) => Err(NativeV2CliError::Local(format!(
            "stored a grading of sample {id} without a quality result: {problem}; {hint}",
            id = job.sample.id,
            hint = retry_hint(&job.sample.id, &arguments.selection())
        ))),
    }
}

/// The result may have cost a lot of time, so it is told at least.
pub(super) fn not_stored(grading: &Grading, error: &NativeV2CliError) -> NativeV2CliError {
    let result = match &grading.result {
        GradingResult::Passed { .. } => "passed".to_owned(),
        GradingResult::Failed {
            exit_code: Some(code),
        } => format!("failed with exit code {code}"),
        GradingResult::Failed { exit_code: None } => "failed by a signal".to_owned(),
        GradingResult::Reviewed { high, medium, low } => {
            format!("{high} high, {medium} medium and {low} low findings")
        }
        GradingResult::NotGraded { reason } => format!("not graded: {reason}"),
    };
    NativeV2CliError::Local(format!(
        "could not store the grading, which ended with this result: {result}. {error}"
    ))
}

/// `selection` holds the options of `bench grade` that select the grader, if there were any.
pub(super) fn retry_hint(sample: &str, selection: &str) -> String {
    format!("grade it again with `zeroshot bench grade {sample}{selection}`")
}

/// Everything that is fixed before the grader starts.
struct Job {
    place: Place,
    folder: SampleFolder,
    sample: Sample,
    grader: PreparedGrader,
    /// What `--like` is to repeat.
    recorded: Option<GradingConditions>,
}

async fn prepare<B: NativeV2CliBackend>(
    arguments: &BenchGradeArgs,
    context: &CliExecutionContext<'_, B>,
) -> Result<Job, NativeV2CliError> {
    let place = Place::find().await?;
    let (folder, sample) = stored(&place, &arguments.sample)?;
    if sample.branch.is_none() || sample.head_commit.is_none() || !folder.patch().is_file() {
        return Err(invalid(&format!(
            "sample {} has no result to grade, because the result of its run could not be \
             collected; run the scenario again with `zeroshot bench run {}`",
            sample.id, sample.scenario.name
        )));
    }
    require_start_commit(&place.root, &sample.scenario.start_commit).await?;
    let file = place.scenario_file(&sample.scenario.name);
    let selected = select(arguments, &place, (&sample, &file))?;
    let input = match &selected.configuration {
        Configuration::Check(_) => Value::Null,
        Configuration::Review { .. } => sampled_input(&sample, &file)?,
    };
    let request = GraderRequest {
        place: &place,
        scenario: &sample.scenario.name,
        start: &sample.scenario.start_commit,
        input,
        configuration: selected.configuration,
        origin: &selected.origin,
    };
    let grader = PreparedGrader::prepare(request, context).await?;
    Ok(Job {
        place,
        folder,
        sample,
        grader,
        recorded: selected.recorded,
    })
}

fn stored(place: &Place, id: &str) -> Result<(SampleFolder, Sample), NativeV2CliError> {
    let folder = SampleFolder::find(&place.state_root, id)?.ok_or_else(|| {
        invalid(&format!(
            "sample {id} does not exist; the folders in {} are named after the samples of each \
             scenario",
            place.state_root.join(super::sample::FOLDER).display()
        ))
    })?;
    if !folder.is_complete() {
        return Err(invalid(&format!(
            "sample {id} is incomplete: {} has no sample.json, because the command that measured \
             it was interrupted; use another sample or run the scenario again",
            folder.path().display()
        )));
    }
    let (_, sample) = folder.read()?;
    Ok((folder, sample))
}

async fn require_start_commit(
    root: &Path,
    start: &SourceRevisionId,
) -> Result<(), NativeV2CliError> {
    if git::resolve_commit(root, start.as_str()).await?.as_ref() == Some(start) {
        return Ok(());
    }
    Err(invalid(&format!(
        "the start commit {start} of the sample is not in this repository; run the command in a \
         checkout of the repository that was measured, or {FETCH_HINT}"
    )))
}

struct Selected {
    configuration: Configuration,
    origin: String,
    recorded: Option<GradingConditions>,
}

fn select(
    arguments: &BenchGradeArgs,
    place: &Place,
    (sample, file): (&Sample, &Path),
) -> Result<Selected, NativeV2CliError> {
    if let Some(other) = &arguments.like {
        let (_, other) = stored(place, other)?;
        let id = other.id;
        let newest = other
            .gradings
            .into_iter()
            .max_by_key(|grading| grading.started_at)
            .ok_or_else(|| {
                invalid(&format!(
                    "sample {id} has no grading whose configuration could be used; name a grader \
                     with `--grader FILE`"
                ))
            })?;
        return Ok(Selected {
            configuration: Configuration::recorded(&newest.conditions),
            origin: format!(
                "the grader recorded with sample {id} (`--grader FILE` names another one)"
            ),
            recorded: Some(newest.conditions),
        });
    }
    let (grader, origin) = match &arguments.grader {
        Some(path) => (
            scenario::load_grader(&place.root, path).map_err(command_error)?,
            format!("the grader in {}", path.display()),
        ),
        None => (
            scenario_grader(place, (sample, file))?,
            format!("the `grader` of the scenario in {}", file.display()),
        ),
    };
    Ok(Selected {
        configuration: Configuration::named(grader, &place.root),
        origin,
        recorded: None,
    })
}

fn scenario_grader(
    place: &Place,
    (sample, file): (&Sample, &Path),
) -> Result<super::grader::Grader, NativeV2CliError> {
    let name = &sample.scenario.name;
    let grader = read_scenario(name, file)?.grader.ok_or_else(|| {
        invalid(&format!(
            "scenario {name} has no `grader`; add one to {}, or name a grader with `--grader FILE`",
            file.display()
        ))
    })?;
    scenario::check_grader(&place.root, &grader, GRADER_FIELD)
        .map_err(|error| scenario_error(name, error))?;
    Ok(grader)
}

/// Only what a grading needs is checked. A graph of the measured run that has moved since is no
/// reason to refuse.
fn read_scenario(name: &str, file: &Path) -> Result<Scenario, NativeV2CliError> {
    if !file.exists() {
        return Err(invalid(&format!(
            "scenario {name} of the sample does not exist here: there is no {}; restore the file, \
             or name a check command with `--grader FILE`, which needs no scenario",
            file.display()
        )));
    }
    scenario::read(file).map_err(|error| scenario_error(name, error))
}

/// A sample does not store the input of its run, only a digest that includes it.
fn sampled_input(sample: &Sample, file: &Path) -> Result<Value, NativeV2CliError> {
    let name = &sample.scenario.name;
    let scenario = read_scenario(name, file)?;
    if scenario.digest()? != sample.scenario.digest {
        return Err(invalid(&format!(
            "scenario {name} has changed since sample {} was measured, so {} no longer holds the \
             input that a review needs; restore the task of the scenario, or use a check command \
             with `--grader FILE`",
            sample.id,
            file.display()
        )));
    }
    Ok(scenario.input)
}

pub(super) fn scenario_error(name: &str, error: LoadError) -> NativeV2CliError {
    match error {
        LoadError::Invalid(problem) => invalid(&format!("scenario {name}: {problem}")),
        LoadError::Command(error) => error,
    }
}

fn command_error(error: LoadError) -> NativeV2CliError {
    match error {
        LoadError::Invalid(problem) => invalid(&problem),
        LoadError::Command(error) => error,
    }
}
