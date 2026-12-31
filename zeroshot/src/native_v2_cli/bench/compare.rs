//! `bench compare`: an experiment, or the newest baseline sample, beside the recent baseline.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::pin::Pin;

use openengine_cluster_protocol::{Sha256Digest, UnixTimestampMillis};
use serde::Serialize;

use super::Answer;
use super::grade::scenario_error;
use super::measurements::{Amount, Contrast, MEASUREMENTS, Sides, Unit, few_samples, two_groups};
use super::place::Place;
use super::run::parse_experiment;
use super::sample::{Outcome, Sample, StoredSample, StoredSamples, Unreadable};
use super::scenario;
use super::terminal::Style;
use super::text::count;
use crate::native_v2_cli::NativeV2CliError;
use crate::native_v2_cli::support::invalid;

#[path = "compare/conditions.rs"]
mod conditions;
#[path = "compare/gradings.rs"]
mod gradings;
#[path = "compare/graph.rs"]
mod graph;
#[path = "compare/line.rs"]
mod line;
#[path = "compare/notes.rs"]
mod notes;
#[path = "compare/rows.rs"]
mod rows;
#[path = "compare/selection.rs"]
mod selection;
#[path = "compare/text.rs"]
mod text;

use conditions::ConditionsContrast;
use gradings::GradingsContrast;
use selection::Request;

#[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
pub struct BenchCompareArgs {
    /// Name of the scenario in .zeroshot/benchmarks, as `bench list` shows it.
    #[arg(value_name = "SCENARIO", value_parser = scenario::parse_name)]
    pub scenario: String,
    /// Compare the samples of this experiment with the baseline. Without it, the newest baseline
    /// sample is compared with the baseline samples before it.
    #[arg(long, value_name = "NAME", value_parser = parse_experiment)]
    pub experiment: Option<String>,
    /// How many days back the baseline reaches.
    #[arg(
        long,
        value_name = "DAYS",
        default_value_t = 7,
        value_parser = clap::value_parser!(u64).range(1..)
    )]
    pub window: u64,
    /// Print one JSON document with exact values. This is the default.
    #[arg(long, conflicts_with = "as_text")]
    pub json: bool,
    /// Print the human-readable comparison with rounded values instead of JSON.
    #[arg(long)]
    pub as_text: bool,
}

/// Creates the future in a frame of its own, which costs every other command no native stack.
/// `is_terminal` tells whether the answer is written to a terminal on stdout.
pub(super) fn execute(
    arguments: &BenchCompareArgs,
    is_terminal: bool,
) -> Pin<Box<dyn Future<Output = Result<Answer, NativeV2CliError>> + '_>> {
    Box::pin(async move {
        let name = &arguments.scenario;
        let place = Place::find().await?;
        let file = place.existing_scenario_file(name)?;
        // Whether the scenario can still run does not matter here, only which task it is.
        let scenario = scenario::read(&file).map_err(|error| scenario_error(name, error))?;
        let stored = StoredSamples::read(&place.state_root, name)?;
        if arguments.as_text {
            stored.report_unreadable();
        }
        let request = Request {
            scenario: name,
            digest: scenario.digest()?,
            experiment: arguments.experiment.as_deref(),
            window_days: arguments.window,
            now: now()?,
        };
        let comparison = Comparison::new(&request, stored)?;
        Answer::new(!arguments.as_text, &comparison, |comparison| {
            comparison.text(&Style::of_stdout(is_terminal))
        })
    })
}

fn now() -> Result<u64, NativeV2CliError> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .ok_or_else(|| invalid("the clock of this machine is wrong; set its date and time"))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Comparison {
    scenario: String,
    scenario_digest: Sha256Digest,
    mode: Mode,
    window_days: u64,
    /// Oldest first on each side.
    samples: Sides<Vec<ListedSample>>,
    warnings: Vec<String>,
    notes: Vec<String>,
    outcome: OutcomeContrast,
    measurements: Vec<MeasurementContrast>,
    conditions: ConditionsContrast,
    /// Left out when no sample has a grading.
    #[serde(skip_serializing_if = "Option::is_none")]
    gradings: Option<GradingsContrast>,
    unreadable: Vec<Unreadable>,
}

/// What the compared side is.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
enum Mode {
    Experiment {
        name: String,
    },
    /// The newest baseline sample.
    Drift,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListedSample {
    id: String,
    path: PathBuf,
    started_at: UnixTimestampMillis,
    outcome: Outcome,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OutcomeContrast {
    #[serde(flatten)]
    sides: Sides<Outcomes>,
    /// Of the success rates, compared side minus baseline.
    difference_percentage_points: Amount,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcomes {
    succeeded: usize,
    samples: usize,
    success_percent: Amount,
    failures: Vec<Failure>,
}

#[derive(Debug, Serialize)]
struct Failure {
    reason: String,
    samples: usize,
}

#[derive(Debug, Serialize)]
struct MeasurementContrast {
    measurement: &'static str,
    unit: Unit,
    #[serde(flatten)]
    contrast: Contrast,
}

impl Comparison {
    fn new(request: &Request<'_>, stored: StoredSamples) -> Result<Self, NativeV2CliError> {
        let unreadable = stored.unreadable;
        let selected = selection::select(request, stored.samples)
            .map_err(|problem| with_unreadable(request, problem, unreadable.len()))?;
        let outcome = OutcomeContrast::of(&selected);
        let samples = selected.map(|side| side.iter().map(ListedSample::from).collect::<Vec<_>>());
        let measurements = measurements(&selected);
        Ok(Self {
            scenario: request.scenario.to_owned(),
            scenario_digest: request.digest.clone(),
            mode: match request.experiment {
                Some(name) => Mode::Experiment {
                    name: name.to_owned(),
                },
                None => Mode::Drift,
            },
            window_days: request.window_days,
            warnings: samples
                .named()
                .into_iter()
                .filter_map(|(side, samples)| few_samples(side, samples.len()))
                .collect(),
            samples,
            notes: notes(&outcome.sides, &measurements),
            outcome,
            measurements,
            conditions: ConditionsContrast::of(&selected)?,
            gradings: GradingsContrast::of(&selected)?,
            unreadable,
        })
    }
}

/// A sample that is missed may be among the records that were skipped.
fn with_unreadable(request: &Request<'_>, problem: String, unreadable: usize) -> NativeV2CliError {
    if unreadable == 0 {
        return invalid(&problem);
    }
    invalid(&format!(
        "{problem}. {} of this scenario could not be read; `zeroshot bench history {}` names the \
         reason",
        count(unreadable, "stored record"),
        request.scenario
    ))
}

fn notes(outcomes: &Sides<Outcomes>, measurements: &[MeasurementContrast]) -> Vec<String> {
    let failed = outcomes.named().into_iter().filter_map(|(side, outcomes)| {
        let failed = outcomes.samples - outcomes.succeeded;
        (failed > 0).then(|| {
            format!(
                "{side} contains {}, whose time and tokens cover only the work done until the \
                 failure",
                count(failed, "failed run")
            )
        })
    });
    let grouped = measurements.iter().flat_map(|measured| {
        let named = (measured.measurement, measured.unit);
        two_groups(named, &measured.contrast.sides)
    });
    std::iter::once(
        "Differences are the median of the compared side minus the median of the baseline."
            .to_owned(),
    )
    .chain(failed)
    .chain(grouped)
    .collect()
}

fn measurements(selected: &Sides<Vec<StoredSample>>) -> Vec<MeasurementContrast> {
    MEASUREMENTS
        .iter()
        .map(|measurement| {
            let read = |stored: &StoredSample| (measurement.read)(&stored.sample);
            MeasurementContrast {
                measurement: measurement.name,
                unit: measurement.unit,
                contrast: Contrast::of(&selected.map(|side| side.iter().map(read).collect())),
            }
        })
        .collect()
}

impl From<&StoredSample> for ListedSample {
    fn from(stored: &StoredSample) -> Self {
        let StoredSample { path, sample } = stored;
        Self {
            id: sample.id.clone(),
            path: path.clone(),
            started_at: sample.started_at,
            outcome: sample.outcome.clone(),
        }
    }
}

impl OutcomeContrast {
    fn of(selected: &Sides<Vec<StoredSample>>) -> Self {
        let sides = selected.map(|side| Outcomes::of(side.iter().map(|stored| &stored.sample)));
        let difference = sides.compared.success_percent.0 - sides.baseline.success_percent.0;
        Self {
            sides,
            difference_percentage_points: Amount(difference),
        }
    }
}

impl Outcomes {
    /// `samples` is not empty.
    fn of<'a>(samples: impl Iterator<Item = &'a Sample>) -> Self {
        let (mut succeeded, mut all) = (0, 0);
        let mut failures = BTreeMap::<&str, usize>::new();
        for sample in samples {
            all += 1;
            match &sample.outcome {
                Outcome::Succeeded {} => succeeded += 1,
                Outcome::Failed { reason } => *failures.entry(reason).or_default() += 1,
            }
        }
        Self {
            succeeded,
            samples: all,
            success_percent: Amount(succeeded as f64 / all as f64 * 100.0),
            failures: failures
                .into_iter()
                .map(|(reason, samples)| Failure {
                    reason: reason.to_owned(),
                    samples,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
#[path = "compare/tests.rs"]
mod tests;
