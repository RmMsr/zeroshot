//! The quality of the results, only between gradings of the same grader configuration.
use std::collections::{BTreeMap, BTreeSet};

use openengine_cluster_protocol::{ScriptCommand, Sha256Digest, UnixTimestampMillis};
use serde::Serialize;

use crate::native_v2_cli::NativeV2CliError;
use crate::native_v2_cli::bench::grading::{GraderKind, Grading, GradingConditions, GradingResult};
use crate::native_v2_cli::bench::measurements::{
    Amount, Contrast, Reading, Sides, Statistics, Unit, few_samples, two_groups,
};
use crate::native_v2_cli::bench::parts::{Agreement, PartValue, PartValues, agreement, unknown_parts};
use crate::native_v2_cli::bench::sample::StoredSample;
use crate::native_v2_cli::bench::text::ListedPart;

const HINT: &str = "`zeroshot bench grade SAMPLE --like OTHER-SAMPLE` grades a sample with the \
                    configuration that is recorded with another one";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GradingsContrast {
    /// Configurations with results on both sides.
    pub(super) groups: Vec<Group>,
    /// Configurations with results on one side only.
    pub(super) not_compared: Vec<OneSided>,
    /// IDs of the samples without any result of a grader.
    pub(super) samples_without_result: Sides<Vec<String>>,
    /// How to get results that can be compared. Null when nothing is left out.
    pub(super) hint: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Configuration {
    pub(super) kind: GraderKind,
    /// Equal for all gradings that are compared.
    pub(super) fingerprint: Sha256Digest,
    /// Only for a check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) command: Option<ScriptCommand>,
    /// Equal fingerprints cannot confirm that these were the same.
    pub(super) unknown_parts: Vec<String>,
    /// The same for efforts that are left to the harness.
    pub(super) unconfirmed_efforts: Vec<UnconfirmedEffort>,
    /// Names the efforts of all agent nodes of a review.
    #[serde(skip)]
    pub(super) efforts: BTreeSet<String>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct UnconfirmedEffort {
    pub(super) part: String,
    #[serde(flatten)]
    pub(super) value: PartValue,
}

impl ListedPart for UnconfirmedEffort {
    fn part(&self) -> &str {
        &self.part
    }

    fn same_effort(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Group {
    #[serde(flatten)]
    pub(super) configuration: Configuration,
    pub(super) samples: Sides<Vec<GradedSample>>,
    #[serde(flatten)]
    pub(super) quality: Quality,
    pub(super) warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct OneSided {
    #[serde(flatten)]
    pub(super) configuration: Configuration,
    pub(super) samples: Sides<Vec<GradedSample>>,
}

/// A sample with all its results of one configuration.
#[derive(Clone, Debug, Serialize)]
pub(super) struct GradedSample {
    pub(super) id: String,
    pub(super) results: Vec<StoredResult>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StoredResult {
    pub(super) id: String,
    pub(super) started_at: UnixTimestampMillis,
    pub(super) result: GradingResult,
}

/// Every sample counts once, however often it was graded.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Quality {
    /// Number of findings: the median of each sample's gradings.
    Findings(Box<Findings>),
    /// Share of each sample's gradings that passed.
    Passed(Passed),
}

#[derive(Debug, Serialize)]
pub(super) struct Findings {
    pub(super) high: Contrast,
    pub(super) medium: Contrast,
    pub(super) low: Contrast,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Passed {
    #[serde(flatten)]
    pub(super) sides: Sides<PassedShare>,
    pub(super) difference_percentage_points: Amount,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PassedShare {
    /// One for each sample, in their order.
    pub(super) percent_values: Vec<Amount>,
    pub(super) mean_percent: Amount,
}

struct Collected {
    configuration: Configuration,
    samples: Sides<Vec<GradedSample>>,
}

impl GradingsContrast {
    /// `None` when no sample has a grading.
    pub(super) fn of(
        selected: &Sides<Vec<StoredSample>>,
    ) -> Result<Option<Self>, NativeV2CliError> {
        let Sides { baseline, compared } = selected;
        let mut all = baseline.iter().chain(compared);
        if all.all(|stored| stored.sample.gradings.is_empty()) {
            return Ok(None);
        }
        let mut configurations = BTreeMap::<String, Collected>::new();
        for stored in baseline {
            collect(
                &mut configurations,
                (stored, |samples| &mut samples.baseline),
            )?;
        }
        for stored in compared {
            collect(
                &mut configurations,
                (stored, |samples| &mut samples.compared),
            )?;
        }
        let (mut groups, mut not_compared) = (Vec::new(), Vec::new());
        for Collected {
            configuration,
            samples,
        } in configurations.into_values()
        {
            if samples.baseline.is_empty() || samples.compared.is_empty() {
                not_compared.push(OneSided {
                    configuration,
                    samples,
                });
            } else {
                groups.push(Group::of(configuration, samples));
            }
        }
        let samples_without_result = selected.map(|side| {
            side.iter()
                .filter(|stored| !stored.sample.gradings.iter().any(has_result))
                .map(|stored| stored.sample.id.clone())
                .collect::<Vec<_>>()
        });
        let left_out = !not_compared.is_empty()
            || !samples_without_result.baseline.is_empty()
            || !samples_without_result.compared.is_empty();
        Ok(Some(Self {
            groups,
            not_compared,
            samples_without_result,
            hint: left_out.then_some(HINT),
        }))
    }
}

/// A grader that gave no result says nothing about the quality.
fn has_result(grading: &Grading) -> bool {
    grading.result.problem().is_none()
}

type Side = fn(&mut Sides<Vec<GradedSample>>) -> &mut Vec<GradedSample>;

fn collect(
    configurations: &mut BTreeMap<String, Collected>,
    (stored, side): (&StoredSample, Side),
) -> Result<(), NativeV2CliError> {
    let id = &stored.sample.id;
    for grading in stored.sample.gradings.iter().filter(|it| has_result(it)) {
        let key = grading.fingerprint.as_str();
        if !configurations.contains_key(key) {
            let collected = Collected {
                configuration: Configuration::of(grading)?,
                samples: Sides {
                    baseline: Vec::new(),
                    compared: Vec::new(),
                },
            };
            configurations.insert(key.to_owned(), collected);
        }
        let Some(collected) = configurations.get_mut(key) else {
            continue;
        };
        let samples = side(&mut collected.samples);
        // The gradings of one sample follow each other.
        if samples.last().is_none_or(|sample| sample.id != *id) {
            samples.push(GradedSample {
                id: id.clone(),
                results: Vec::new(),
            });
        }
        if let Some(sample) = samples.last_mut() {
            sample.results.push(StoredResult {
                id: grading.id.clone(),
                started_at: grading.started_at,
                result: grading.result.clone(),
            });
        }
    }
    Ok(())
}

impl Configuration {
    fn of(grading: &Grading) -> Result<Self, NativeV2CliError> {
        let values = grading.conditions.values()?;
        let efforts = match &grading.conditions {
            GradingConditions::Check(_) => BTreeSet::new(),
            GradingConditions::Review(review) => review.effort_parts(),
        };
        Ok(Self {
            kind: grading.kind,
            fingerprint: grading.fingerprint.clone(),
            command: match &grading.conditions {
                GradingConditions::Check(check) => Some(check.command.clone()),
                GradingConditions::Review(_) => None,
            },
            unknown_parts: unknown_parts(&values),
            unconfirmed_efforts: unconfirmed_efforts(&efforts, &values),
            efforts,
        })
    }
}

/// The conditions of all gradings with the same fingerprint are equal, so those of one tell.
fn unconfirmed_efforts(efforts: &BTreeSet<String>, values: &PartValues) -> Vec<UnconfirmedEffort> {
    let unconfirmed = efforts
        .iter()
        .filter(|part| agreement(&[values], part) == Agreement::Unconfirmed);
    unconfirmed
        .map(|part| UnconfirmedEffort {
            part: part.clone(),
            value: PartValue::of(Some(values), part),
        })
        .collect()
}

impl Group {
    fn of(configuration: Configuration, samples: Sides<Vec<GradedSample>>) -> Self {
        let quality = match configuration.kind {
            GraderKind::Check => Quality::Passed(Passed::of(&samples)),
            GraderKind::Review => Quality::Findings(Box::new(Findings::of(&samples))),
        };
        let mut warnings: Vec<_> = samples
            .named()
            .into_iter()
            .filter_map(|(side, samples)| {
                few_samples(&format!("{side} of this grader"), samples.len())
            })
            .collect();
        if let Quality::Findings(findings) = &quality {
            let grouped = findings
                .rows()
                .into_iter()
                .flat_map(|(severity, contrast)| {
                    two_groups((severity, Unit::Count), &contrast.sides)
                });
            warnings.extend(grouped);
        }
        Self {
            configuration,
            samples,
            quality,
            warnings,
        }
    }
}

impl Findings {
    fn of(samples: &Sides<Vec<GradedSample>>) -> Self {
        let contrast = |count: fn(&GradingResult) -> Option<u64>| {
            Contrast::of(&samples.map(|side| {
                side.iter()
                    .map(|sample| sample.median(count))
                    .collect::<Vec<_>>()
            }))
        };
        Self {
            high: contrast(|result| findings(result).map(|[high, _, _]| high)),
            medium: contrast(|result| findings(result).map(|[_, medium, _]| medium)),
            low: contrast(|result| findings(result).map(|[_, _, low]| low)),
        }
    }

    pub(super) fn rows(&self) -> [(&'static str, &Contrast); 3] {
        [
            ("high", &self.high),
            ("medium", &self.medium),
            ("low", &self.low),
        ]
    }
}

fn findings(result: &GradingResult) -> Option<[u64; 3]> {
    match result {
        GradingResult::Reviewed { high, medium, low } => Some([*high, *medium, *low]),
        _ => None,
    }
}

impl GradedSample {
    fn median(&self, count: fn(&GradingResult) -> Option<u64>) -> Option<Reading> {
        let counts: Vec<_> = self
            .results
            .iter()
            .map(|stored| count(&stored.result).map(|count| Reading::complete(count as f64)))
            .collect();
        let median = Statistics::of(&counts).median?;
        Some(Reading::complete(median.0))
    }

    fn passed_percent(&self) -> f64 {
        let passed = self
            .results
            .iter()
            .filter(|stored| matches!(stored.result, GradingResult::Passed { .. }))
            .count();
        passed as f64 / self.results.len() as f64 * 100.0
    }
}

impl Passed {
    /// Neither side is empty.
    fn of(samples: &Sides<Vec<GradedSample>>) -> Self {
        let sides = samples.map(|side| {
            let percent: Vec<_> = side.iter().map(GradedSample::passed_percent).collect();
            PassedShare {
                mean_percent: Amount(percent.iter().sum::<f64>() / percent.len() as f64),
                percent_values: percent.into_iter().map(Amount).collect(),
            }
        });
        let difference = sides.compared.mean_percent.0 - sides.baseline.mean_percent.0;
        Self {
            sides,
            difference_percentage_points: Amount(difference),
        }
    }
}
