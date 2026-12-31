//! Whether the compared samples started under the same conditions.
use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::json;

use crate::native_v2_cli::NativeV2CliError;
use crate::native_v2_cli::bench::conditions::Conditions;
use crate::native_v2_cli::bench::host::Host;
use crate::native_v2_cli::bench::measurements::Sides;
use crate::native_v2_cli::bench::parts::{
    self, Agreement, HOST, PartValue, PartValues, agreement, names, part_values, parts,
};
use crate::native_v2_cli::bench::sample::{Sample, StoredSample};
use crate::native_v2_cli::bench::text::ListedPart;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConditionsContrast {
    /// Parts for which not all samples agree.
    pub(super) differences: Vec<PartContrast>,
    /// Parts that may be equal or not, because a value is unknown or left to the harness.
    pub(super) unconfirmed: Vec<PartContrast>,
    /// IDs of the samples about whose conditions nothing is known.
    pub(super) unknown_samples: Sides<Vec<String>>,
    /// Names the efforts of all agent nodes, also of those that are equal.
    #[serde(skip)]
    pub(super) efforts: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PartContrast {
    pub(super) part: String,
    /// False for tags and the host. They can explain a difference all the same.
    pub(super) in_fingerprint: bool,
    #[serde(flatten)]
    pub(super) values: Sides<Vec<CountedValue>>,
}

impl ListedPart for PartContrast {
    fn part(&self) -> &str {
        &self.part
    }

    fn same_effort(&self, other: &Self) -> bool {
        let Sides { baseline, compared } = &self.values;
        let mut values = baseline.iter().chain(compared);
        values.all(|counted| counted.value != PartValue::Absent)
            && *baseline == other.values.baseline
            && *compared == other.values.compared
    }
}

/// A value and how many samples of one side have it.
#[derive(Debug, PartialEq, Serialize)]
pub(super) struct CountedValue {
    #[serde(flatten)]
    pub(super) value: PartValue,
    pub(super) samples: usize,
}

/// Parts of the same origin of all samples. `None` are those of a sample with unknown conditions.
struct Family {
    in_fingerprint: bool,
    samples: Sides<Vec<Option<PartValues>>>,
}

impl ConditionsContrast {
    pub(super) fn of(selected: &Sides<Vec<StoredSample>>) -> Result<Self, NativeV2CliError> {
        let families = [
            Family::of(selected, (true, parts::conditions))?,
            Family::of(selected, (false, tags))?,
            Family::of(selected, (false, host))?,
        ];
        let mut contrast = Self {
            differences: Vec::new(),
            unconfirmed: Vec::new(),
            unknown_samples: selected.map(|side| {
                let unknown = side
                    .iter()
                    .filter(|stored| stored.sample.conditions.is_none());
                unknown.map(|stored| stored.sample.id.clone()).collect()
            }),
            efforts: selected
                .baseline
                .iter()
                .chain(&selected.compared)
                .filter_map(|stored| stored.sample.conditions.as_ref())
                .flat_map(Conditions::effort_parts)
                .collect(),
        };
        for family in &families {
            family.add_to(&mut contrast);
        }
        Ok(contrast)
    }

    /// Nothing differs, and nothing is unknown either.
    pub(super) fn all_equal(&self) -> bool {
        let Sides { baseline, compared } = &self.unknown_samples;
        self.differences.is_empty()
            && self.unconfirmed.is_empty()
            && baseline.is_empty()
            && compared.is_empty()
    }
}

type Read = fn(&Sample) -> Result<Option<PartValues>, NativeV2CliError>;

impl Family {
    fn of(
        selected: &Sides<Vec<StoredSample>>,
        (in_fingerprint, read): (bool, Read),
    ) -> Result<Self, NativeV2CliError> {
        let all = |side: &[StoredSample]| {
            let parts = side.iter().map(|stored| read(&stored.sample));
            parts.collect::<Result<Vec<_>, _>>()
        };
        Ok(Self {
            in_fingerprint,
            samples: Sides {
                baseline: all(&selected.baseline)?,
                compared: all(&selected.compared)?,
            },
        })
    }

    fn known(&self) -> impl Iterator<Item = &PartValues> {
        let Sides { baseline, compared } = &self.samples;
        baseline.iter().chain(compared).flatten()
    }

    fn add_to(&self, contrast: &mut ConditionsContrast) {
        let known: Vec<_> = self.known().collect();
        for part in names(self.known()) {
            let list = match agreement(&known, part) {
                Agreement::Equal => continue,
                Agreement::Differs => &mut contrast.differences,
                Agreement::Unconfirmed => &mut contrast.unconfirmed,
            };
            list.push(PartContrast {
                part: part.to_owned(),
                in_fingerprint: self.in_fingerprint,
                values: self.samples.map(|side| counted(side, part)),
            });
        }
    }
}

/// The distinct values in the order in which they first occurred.
fn counted(side: &[Option<PartValues>], part: &str) -> Vec<CountedValue> {
    let mut counted: Vec<CountedValue> = Vec::new();
    for values in side {
        let value = PartValue::of(values.as_ref(), part);
        match counted.iter_mut().find(|counted| counted.value == value) {
            Some(counted) => counted.samples += 1,
            None => counted.push(CountedValue { value, samples: 1 }),
        }
    }
    counted
}

fn tags(sample: &Sample) -> Result<Option<PartValues>, NativeV2CliError> {
    let parts = parts(&json!({ "tags": sample.tags }))?;
    Ok(Some(part_values(parts)))
}

/// Every value of an unrecorded host is unknown.
fn host(sample: &Sample) -> Result<Option<PartValues>, NativeV2CliError> {
    let unrecorded = Host::unrecorded();
    let host = sample.host.as_ref().unwrap_or(&unrecorded);
    let mut values = part_values(parts(&json!({ HOST: host }))?);
    if sample.host.is_none() {
        values
            .values_mut()
            .for_each(|value| *value = PartValue::Unknown);
    }
    Ok(Some(values))
}
