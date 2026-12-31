//! `bench history`: all samples of a scenario over time.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::pin::Pin;

use openengine_cluster_protocol::{Sha256Digest, UnixTimestampMillis};
use serde::Serialize;

use super::Answer;
use super::grading::{GraderKind, GradingResult};
use super::measurements::{Amount, MEASUREMENTS};
use super::parts::{self, Agreement, PartValue, PartValues, agreement};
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
    /// This and `unconfirmed` are never both empty.
    differences: Vec<ChangedPart>,
    /// Parts that may be equal or not, because one of the two values is unknown.
    unconfirmed: Vec<ChangedPart>,
}

#[derive(Debug, Serialize)]
struct ChangedPart {
    part: String,
    /// The last value that is certain, or unknown when there never was one.
    earlier: PartValue,
    later: PartValue,
    /// ID of the sample with the earlier value, when that is an older one than for the whole change.
    #[serde(skip_serializing_if = "Option::is_none")]
    since: Option<String>,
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

/// A sample whose conditions are known.
struct Known {
    id: String,
    fingerprint: Sha256Digest,
    values: PartValues,
}

/// The samples with known conditions before another one.
struct Past {
    /// Of the closest one.
    id: String,
    fingerprint: Sha256Digest,
    /// Every part that one of them has.
    tracks: BTreeMap<String, Track>,
}

/// What the samples so far say about one part. Those in which the node was not reached say nothing.
#[derive(Default)]
struct Track {
    /// The last value that is known or certainly not there, and the ID of its sample.
    certain: Option<(String, PartValue)>,
    /// Whether the value was unknown after that.
    unknown: bool,
}

impl History {
    pub(super) fn new(scenario: &str, stored: StoredSamples) -> Result<Self, NativeV2CliError> {
        let mut samples: Vec<Entry> = Vec::with_capacity(stored.samples.len());
        let mut past: Option<Past> = None;
        for StoredSample { path, sample } in stored.samples {
            let known = known_conditions(&sample)?;
            let fingerprint = known.as_ref().map(|known| known.fingerprint.clone());
            let conditions_change = known.and_then(|later| match &mut past {
                Some(past) => past.add(later),
                None => {
                    past = Some(Past::new(later));
                    None
                }
            });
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
                fingerprint,
                task_change,
                conditions_change,
            });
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

fn known_conditions(sample: &Sample) -> Result<Option<Known>, NativeV2CliError> {
    let values = parts::conditions(sample)?;
    let known = values.zip(sample.fingerprint.clone());
    Ok(known.map(|(values, fingerprint)| Known {
        id: sample.id.clone(),
        fingerprint,
        values,
    }))
}

impl Past {
    fn new(first: Known) -> Self {
        let mut tracks = BTreeMap::new();
        for (part, value) in first.values {
            let mut track = Track::default();
            track.record(&first.id, value);
            tracks.insert(part, track);
        }
        Self {
            id: first.id,
            fingerprint: first.fingerprint,
            tracks,
        }
    }

    /// Adds the next sample and answers what changed with it. Equal fingerprints are no change, and
    /// neither are different ones that no part explains: a value that is unknown on both sides, or
    /// a node that was not reached.
    fn add(&mut self, later: Known) -> Option<ConditionsChange> {
        let mut change = ConditionsChange {
            since: self.id.clone(),
            differences: Vec::new(),
            unconfirmed: Vec::new(),
        };
        for part in later.values.keys() {
            if !self.tracks.contains_key(part) {
                let mut track = Track::default();
                track.record(&self.id, PartValue::Absent);
                self.tracks.insert(part.clone(), track);
            }
        }
        for (part, track) in &mut self.tracks {
            let value = PartValue::of(Some(&later.values), part);
            if let Some((since, earlier)) = track.reference(&value) {
                let list = match agreement(&[earlier.clone(), value.clone()]) {
                    Agreement::Equal => None,
                    Agreement::Differs => Some(&mut change.differences),
                    Agreement::Unconfirmed => Some(&mut change.unconfirmed),
                };
                if let Some(list) = list {
                    list.push(ChangedPart {
                        part: part.clone(),
                        earlier,
                        later: value.clone(),
                        since: since.filter(|since| *since != change.since),
                    });
                }
            }
            track.record(&later.id, value);
        }
        let same = self.fingerprint == later.fingerprint;
        self.id = later.id;
        self.fingerprint = later.fingerprint;
        let explained = !change.differences.is_empty() || !change.unconfirmed.is_empty();
        (!same && explained).then_some(change)
    }
}

impl Track {
    /// The earlier value to compare with, and the ID of its sample if it is certain. `None` when
    /// there is none, or when the value was unknown before and still is.
    fn reference(&self, later: &PartValue) -> Option<(Option<String>, PartValue)> {
        if self.unknown && *later == PartValue::Unknown {
            return None;
        }
        match &self.certain {
            Some((id, value)) => Some((Some(id.clone()), value.clone())),
            None => self.unknown.then_some((None, PartValue::Unknown)),
        }
    }

    fn record(&mut self, id: &str, value: PartValue) {
        match value {
            PartValue::Unknown => self.unknown = true,
            // The node exists, so its absence before is no value to compare the next one with.
            PartValue::NotReached => {
                self.certain
                    .take_if(|(_, certain)| *certain == PartValue::Absent);
            }
            PartValue::Known(_) | PartValue::Absent => {
                self.certain = Some((id.to_owned(), value));
                self.unknown = false;
            }
        }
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
