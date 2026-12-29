//! `bench history`: all samples of a scenario over time.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::pin::Pin;

use openengine_cluster_protocol::{Sha256Digest, UnixTimestampMillis};
use serde::Serialize;

use super::Answer;
use super::grading::{GraderKind, GradingResult};
use super::measurements::{Amount, MEASUREMENTS};
use super::parts::{self, Agreement, PartValue, Parts, agreement, names};
use super::place::Place;
use super::sample::{Outcome, Role, Sample, StoredSample, StoredSamples, Unreadable};
use super::scenario;
use crate::native_v2_cli::NativeV2CliError;
use crate::native_v2_cli::support::default_local_state_root;

#[path = "history/text.rs"]
mod text;

#[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
pub struct BenchHistoryArgs {
    /// Name of the scenario, as `bench list` shows it.
    #[arg(value_name = "SCENARIO", value_parser = scenario::parse_name)]
    pub scenario: String,
    /// Print one JSON document with exact values instead of text.
    #[arg(long)]
    pub json: bool,
}

/// Creates the future in a frame of its own, which costs every other command no native stack.
pub(super) fn execute(
    arguments: &BenchHistoryArgs,
) -> Pin<Box<dyn Future<Output = Result<Answer, NativeV2CliError>> + '_>> {
    Box::pin(async move {
        let name = &arguments.scenario;
        let stored = StoredSamples::read(&default_local_state_root()?, name)?;
        if !arguments.json {
            stored.report_unreadable();
        }
        // Its samples are enough to know that there is, or was, such a scenario.
        if stored.samples.is_empty() && stored.unreadable.is_empty() {
            Place::find().await?.existing_scenario_file(name)?;
        }
        let history = History::new(name, stored)?;
        Answer::new(arguments.json, &history, History::text)
    })
}

#[derive(Debug, Serialize)]
pub(super) struct History {
    scenario: String,
    /// Oldest first.
    samples: Vec<Entry>,
    unreadable: Vec<Unreadable>,
    /// What to do when there is no sample.
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    path: PathBuf,
    started_at: UnixTimestampMillis,
    role: Role,
    experiment: Option<String>,
    tags: BTreeMap<String, String>,
    outcome: Outcome,
    scenario_digest: Sha256Digest,
    /// Null when the conditions are unknown. A stored fingerprint then says nothing.
    fingerprint: Option<Sha256Digest>,
    /// Null when this sample and the one before it solved the same task.
    task_change: Option<TaskChange>,
    conditions_change: Option<ConditionsChange>,
    measurements: BTreeMap<&'static str, Value>,
    gradings: Vec<GradingEntry>,
}

/// Null is unknown.
#[derive(Clone, Copy, Debug, Serialize)]
struct Value {
    value: Option<Amount>,
    incomplete: bool,
}

#[derive(Debug, Serialize)]
struct TaskChange {
    /// ID of the sample before this one.
    since: String,
    earlier: Sha256Digest,
    later: Sha256Digest,
}

#[derive(Debug, Serialize)]
struct ConditionsChange {
    /// ID of the closest earlier sample with known conditions.
    since: String,
    differences: Vec<ChangedPart>,
    /// Parts that may be equal or not, because one of the two values is unknown.
    unconfirmed: Vec<ChangedPart>,
}

#[derive(Debug, Serialize)]
struct ChangedPart {
    part: String,
    earlier: PartValue,
    later: PartValue,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GradingEntry {
    id: String,
    started_at: UnixTimestampMillis,
    kind: GraderKind,
    fingerprint: Sha256Digest,
    result: GradingResult,
}

/// A sample whose conditions are known, for those after it.
struct Reference {
    id: String,
    fingerprint: Sha256Digest,
    parts: Parts,
}

impl History {
    pub(super) fn new(scenario: &str, stored: StoredSamples) -> Result<Self, NativeV2CliError> {
        let mut samples: Vec<Entry> = Vec::with_capacity(stored.samples.len());
        let mut reference: Option<Reference> = None;
        for StoredSample { path, sample } in stored.samples {
            let known = known_conditions(&sample)?;
            let conditions_change = known
                .as_ref()
                .zip(reference.as_ref())
                .filter(|(later, earlier)| later.fingerprint != earlier.fingerprint)
                .map(|(later, earlier)| ConditionsChange::between(earlier, later));
            let task_change = samples.last().and_then(|before| {
                (before.scenario_digest != sample.scenario.digest).then(|| TaskChange {
                    since: before.id.clone(),
                    earlier: before.scenario_digest.clone(),
                    later: sample.scenario.digest.clone(),
                })
            });
            samples.push(Entry {
                measurements: measurements(&sample),
                gradings: gradings(&sample),
                id: sample.id,
                path,
                started_at: sample.started_at,
                role: sample.role,
                experiment: sample.experiment,
                tags: sample.tags,
                outcome: sample.outcome,
                scenario_digest: sample.scenario.digest,
                fingerprint: known.as_ref().map(|known| known.fingerprint.clone()),
                task_change,
                conditions_change,
            });
            reference = known.or(reference);
        }
        Ok(Self {
            scenario: scenario.to_owned(),
            hint: samples
                .is_empty()
                .then(|| format!("run `zeroshot bench run {scenario}` to measure the scenario")),
            samples,
            unreadable: stored.unreadable,
        })
    }
}

fn known_conditions(sample: &Sample) -> Result<Option<Reference>, NativeV2CliError> {
    let Some((conditions, fingerprint)) =
        sample.conditions.as_ref().zip(sample.fingerprint.as_ref())
    else {
        return Ok(None);
    };
    Ok(Some(Reference {
        id: sample.id.clone(),
        fingerprint: fingerprint.clone(),
        parts: parts::parts(conditions)?,
    }))
}

impl ConditionsChange {
    fn between(earlier: &Reference, later: &Reference) -> Self {
        let mut change = Self {
            since: earlier.id.clone(),
            differences: Vec::new(),
            unconfirmed: Vec::new(),
        };
        for part in names([&earlier.parts, &later.parts]) {
            let values = [earlier, later].map(|side| PartValue::of(Some(&side.parts), part));
            // A part that is unknown on both sides did not cause the other fingerprint.
            if values[0] == values[1] {
                continue;
            }
            let list = match agreement(&values) {
                Agreement::Equal => continue,
                Agreement::Differs => &mut change.differences,
                Agreement::Unconfirmed => &mut change.unconfirmed,
            };
            let [earlier, later] = values;
            list.push(ChangedPart {
                part: part.to_owned(),
                earlier,
                later,
            });
        }
        change
    }
}

fn measurements(sample: &Sample) -> BTreeMap<&'static str, Value> {
    MEASUREMENTS
        .iter()
        .map(|measurement| {
            let reading = (measurement.read)(sample);
            let value = Value {
                value: reading.map(|reading| Amount(reading.value)),
                incomplete: reading.is_some_and(|reading| reading.incomplete),
            };
            (measurement.name, value)
        })
        .collect()
}

fn gradings(sample: &Sample) -> Vec<GradingEntry> {
    sample
        .gradings
        .iter()
        .map(|grading| GradingEntry {
            id: grading.id.clone(),
            started_at: grading.started_at,
            kind: grading.kind,
            fingerprint: grading.fingerprint.clone(),
            result: grading.result.clone(),
        })
        .collect()
}

#[cfg(test)]
#[path = "history/tests.rs"]
mod tests;
