//! `bench history`: all samples of a scenario over time.
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::pin::Pin;

use openengine_cluster_protocol::{Sha256Digest, UnixTimestampMillis};
use serde::Serialize;

use super::Answer;
use super::conditions::Conditions;
use super::grading::{GraderKind, GradingResult};
use super::measurements::{Amount, MEASUREMENTS};
use super::parts::{self, Agreement, PartValue, PartValues, value_agreement};
use super::place::Place;
use super::run::{parse_experiment, parse_tag};
use super::sample::{Outcome, Role, Sample, StoredSample, StoredSamples, Unreadable};
use super::scenario;
use super::text::ListedPart;
use crate::native_v2_cli::NativeV2CliError;
use crate::native_v2_cli::support::default_local_state_root;

#[path = "history/text.rs"]
mod text;

#[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
pub struct BenchHistoryArgs {
    /// Name of the scenario, as `bench list` shows it.
    #[arg(value_name = "SCENARIO", value_parser = scenario::parse_name)]
    pub scenario: String,
    /// List only the samples of this experiment.
    #[arg(long, value_name = "NAME", value_parser = parse_experiment)]
    pub experiment: Option<String>,
    /// List only the samples that carry this tag with exactly this value. Can be given only once.
    #[arg(long, value_name = "KEY=VALUE", value_parser = parse_tag)]
    pub tag: Option<(String, String)>,
    /// Print the human-readable history with rounded values instead of JSON.
    #[arg(long)]
    pub as_text: bool,
}

impl BenchHistoryArgs {
    fn selects(&self, sample: &Sample) -> bool {
        let experiment = self.experiment.as_ref().is_none_or(|name| {
            sample.role == Role::Experiment && sample.experiment.as_ref() == Some(name)
        });
        let tag = self
            .tag
            .as_ref()
            .is_none_or(|(key, value)| sample.tags.get(key) == Some(value));
        experiment && tag
    }
}

/// Creates the future in a frame of its own, which costs every other command no native stack.
pub(super) fn execute(
    arguments: &BenchHistoryArgs,
) -> Pin<Box<dyn Future<Output = Result<Answer, NativeV2CliError>> + '_>> {
    Box::pin(async move {
        let name = &arguments.scenario;
        let stored = StoredSamples::read(&default_local_state_root()?, name)?;
        if arguments.as_text {
            stored.report_unreadable();
        }
        // Its samples are enough to know that there is, or was, such a scenario.
        if stored.samples.is_empty() && stored.unreadable.is_empty() {
            Place::find().await?.existing_scenario_file(name)?;
        }
        let history = History::selected(arguments, stored)?;
        Answer::new(!arguments.as_text, &history, History::text)
    })
}

#[derive(Debug, Serialize)]
pub(super) struct History {
    scenario: String,
    /// Oldest first.
    samples: Vec<Entry>,
    unreadable: Vec<Unreadable>,
    /// What to do when no sample is listed.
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
    /// Parts that may be equal or not, because one of the two values is unknown or left to the harness.
    unconfirmed: Vec<ChangedPart>,
    /// Names the efforts of all agent nodes before or after the change, also of those that are equal.
    #[serde(skip)]
    efforts: BTreeSet<String>,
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
    efforts: BTreeSet<String>,
}

/// The samples with known conditions before another one.
struct Past {
    /// Of the closest one.
    id: String,
    /// Names the efforts of the agent nodes of the closest one.
    efforts: BTreeSet<String>,
    /// Every part that one of them has.
    tracks: BTreeMap<String, Track>,
}

/// What the samples so far say about one part. Those in which the node was not reached say nothing.
#[derive(Default)]
struct Track {
    /// The last value that is known, not set or certainly not there, and the ID of its sample.
    certain: Option<(String, PartValue)>,
    /// Whether the value was unknown after that.
    unknown: bool,
}

impl History {
    /// The history of only those samples that match every filter, as if there were no others.
    fn selected(
        arguments: &BenchHistoryArgs,
        mut stored: StoredSamples,
    ) -> Result<Self, NativeV2CliError> {
        let scenario = &arguments.scenario;
        let any_stored = !stored.samples.is_empty();
        stored
            .samples
            .retain(|stored| arguments.selects(&stored.sample));
        let none_matches = any_stored && stored.samples.is_empty();
        let mut history = Self::new(scenario, stored)?;
        if none_matches {
            history.hint = Some(format!(
                "no stored sample matches the filter; run `zeroshot bench history {scenario}` to \
                 list all of them"
            ));
        }
        Ok(history)
    }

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
    let conditions = sample.conditions.as_ref();
    Ok(known.map(|(values, fingerprint)| Known {
        id: sample.id.clone(),
        fingerprint,
        values,
        efforts: conditions.map(Conditions::effort_parts).unwrap_or_default(),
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
            efforts: first.efforts,
            tracks,
        }
    }

    /// Adds the next sample and answers what changed with it. Only the parts decide. The fingerprint
    /// is equal for a node that was not reached and one whose models are unknown, and it can differ
    /// although no part explains it.
    fn add(&mut self, later: Known) -> Option<ConditionsChange> {
        let mut change = ConditionsChange {
            since: self.id.clone(),
            differences: Vec::new(),
            unconfirmed: Vec::new(),
            efforts: self.efforts.union(&later.efforts).cloned().collect(),
        };
        let mut defaults = Vec::new();
        let mut known = BTreeSet::new();
        for part in later.values.keys() {
            if !self.tracks.contains_key(part) {
                let mut track = Track::default();
                track.record(&self.id, PartValue::Absent);
                self.tracks.insert(part.clone(), track);
            }
        }
        for (part, track) in &mut self.tracks {
            let value = PartValue::of(Some(&later.values), part);
            if track.known_on_both_sides(&self.id, &value) {
                known.insert(part.clone());
            }
            if let Some((since, earlier)) = track.reference(&value) {
                let list = match value_agreement(&[earlier.clone(), value.clone()]) {
                    Agreement::Equal => None,
                    Agreement::Differs => Some(&mut change.differences),
                    Agreement::Unconfirmed if earlier == PartValue::HarnessDefault => {
                        Some(&mut defaults)
                    }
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
        self.id = later.id;
        self.efforts = later.efforts;
        change.add_defaults(defaults, &known);
        let explained = !change.differences.is_empty() || !change.unconfirmed.is_empty();
        explained.then_some(change)
    }
}

impl ConditionsChange {
    /// Adds the efforts that were and are left to the harness. Such a default can only have changed
    /// where something listed here decides it. Without that, a harness that never names its model would
    /// mark every sample. The requested model and its provider decide nothing by themselves, but while
    /// the resolved models are not in `known`, the parts with a known value in both this sample and the
    /// closest earlier one, a change of the request is the only hint that another model answered.
    fn add_defaults(&mut self, defaults: Vec<ChangedPart>, known: &BTreeSet<String>) {
        let listed = |part: &String| {
            let mut changed = self.differences.iter().chain(&self.unconfirmed);
            changed.any(|changed| changed.part == *part)
        };
        let mut possible = defaults;
        possible.retain(|effort| {
            let effort = &effort.part;
            let models_known = known.contains(&Conditions::resolved_models_beside(effort));
            let behind = Conditions::parts_behind_default_effort(effort);
            let requesting = Conditions::parts_requesting_model(effort);
            behind.iter().any(listed) || (!models_known && requesting.iter().any(listed))
        });
        self.unconfirmed.extend(possible);
        self.unconfirmed
            .sort_by(|one, other| one.part.cmp(&other.part));
    }
}

impl ListedPart for ChangedPart {
    fn part(&self) -> &str {
        &self.part
    }

    fn same_effort(&self, other: &Self) -> bool {
        let values = |changed: &Self| (changed.earlier.clone(), changed.later.clone());
        let missing = [&self.earlier, &self.later].contains(&&PartValue::Absent);
        !missing && values(self) == values(other) && self.since == other.since
    }
}

impl Track {
    /// The earlier value to compare with, and the ID of its sample if it is certain. `None` when
    /// there is none, when the value was unknown before and still is, or when the node was not
    /// reached this time.
    fn reference(&self, later: &PartValue) -> Option<(Option<String>, PartValue)> {
        let still_unknown = self.unknown && *later == PartValue::Unknown;
        if still_unknown || *later == PartValue::NotReached {
            return None;
        }
        match &self.certain {
            Some((id, value)) => Some((Some(id.clone()), value.clone())),
            None => self.unknown.then_some((None, PartValue::Unknown)),
        }
    }

    /// Whether the value is known in both the closest earlier sample, which has the ID `closest`, and
    /// the later one. Unknown and not reached are not, even if a still older sample has a known value.
    fn known_on_both_sides(&self, closest: &str, later: &PartValue) -> bool {
        let earlier = matches!(&self.certain, Some((id, PartValue::Known(_))) if id == closest);
        earlier && matches!(later, PartValue::Known(_))
    }

    fn record(&mut self, id: &str, value: PartValue) {
        match value {
            // The part exists, so its absence before is no value to compare the next one with.
            PartValue::Unknown | PartValue::NotReached => {
                self.unknown |= value == PartValue::Unknown;
                self.certain
                    .take_if(|(_, certain)| *certain == PartValue::Absent);
            }
            PartValue::Known(_)
            | PartValue::HarnessDefault
            | PartValue::ReasoningNotEnabled
            | PartValue::Absent => {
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
