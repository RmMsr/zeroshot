//! Whether the compared samples started under the same conditions.
use serde::Serialize;
use serde_json::{Value, json};

use crate::native_v2_cli::NativeV2CliError;
use crate::native_v2_cli::bench::host::Host;
use crate::native_v2_cli::bench::measurements::Sides;
use crate::native_v2_cli::bench::parts::{HOST, PartValue, Parts, names, parts};
use crate::native_v2_cli::bench::sample::{Sample, StoredSample};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConditionsContrast {
    /// Parts for which not all samples agree.
    pub(super) differences: Vec<PartContrast>,
    /// Parts that may be equal or not, because a value is unknown.
    pub(super) unconfirmed: Vec<PartContrast>,
    /// IDs of the samples about whose conditions nothing is known.
    pub(super) unknown_samples: Sides<Vec<String>>,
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

/// A value and how many samples of one side have it.
#[derive(Debug, Serialize)]
pub(super) struct CountedValue {
    #[serde(flatten)]
    pub(super) value: PartValue,
    pub(super) samples: usize,
}

/// Parts of the same origin of all samples. `None` are those of a sample with unknown conditions.
struct Family {
    in_fingerprint: bool,
    samples: Sides<Vec<Option<Parts>>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Agreement {
    Equal,
    Differs,
    Unconfirmed,
}

impl ConditionsContrast {
    pub(super) fn of(selected: &Sides<Vec<StoredSample>>) -> Result<Self, NativeV2CliError> {
        let families = [
            Family::of(selected, (true, conditions))?,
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

type Read = fn(&Sample) -> Result<Option<Parts>, NativeV2CliError>;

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

    fn known(&self) -> impl Iterator<Item = &Parts> {
        let Sides { baseline, compared } = &self.samples;
        baseline.iter().chain(compared).flatten()
    }

    fn add_to(&self, contrast: &mut ConditionsContrast) {
        for part in names(self.known()) {
            let values: Vec<_> = self
                .known()
                .map(|parts| PartValue::of(Some(parts), part))
                .collect();
            let list = match agreement(&values) {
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

/// A part that exists for one sample and not for another differs, even if its value is unknown.
fn agreement(values: &[PartValue]) -> Agreement {
    let mut known = values
        .iter()
        .filter(|value| matches!(value, PartValue::Known(_)));
    let first = known.next();
    let several = known.any(|value| Some(value) != first);
    let missing = values.contains(&PartValue::Absent);
    let exists = values.iter().any(|value| *value != PartValue::Absent);
    if several || (missing && exists) {
        Agreement::Differs
    } else if values.contains(&PartValue::Unknown) {
        Agreement::Unconfirmed
    } else {
        Agreement::Equal
    }
}

/// The distinct values in the order in which they first occurred.
fn counted(side: &[Option<Parts>], part: &str) -> Vec<CountedValue> {
    let mut counted: Vec<CountedValue> = Vec::new();
    for parts in side {
        let value = PartValue::of(parts.as_ref(), part);
        match counted.iter_mut().find(|counted| counted.value == value) {
            Some(counted) => counted.samples += 1,
            None => counted.push(CountedValue { value, samples: 1 }),
        }
    }
    counted
}

fn conditions(sample: &Sample) -> Result<Option<Parts>, NativeV2CliError> {
    sample.conditions.as_ref().map(parts).transpose()
}

fn tags(sample: &Sample) -> Result<Option<Parts>, NativeV2CliError> {
    parts(&json!({ "tags": sample.tags })).map(Some)
}

/// Every value of an unrecorded host is unknown.
fn host(sample: &Sample) -> Result<Option<Parts>, NativeV2CliError> {
    let unrecorded = Host::unrecorded();
    let host = sample.host.as_ref().unwrap_or(&unrecorded);
    let mut parts = parts(&json!({ HOST: host }))?;
    if sample.host.is_none() {
        parts.values_mut().for_each(|value| *value = Value::Null);
    }
    Ok(Some(parts))
}
