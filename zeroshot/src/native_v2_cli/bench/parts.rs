//! Conditions as single named parts, to name those that differ.
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use super::super::NativeV2CliError;
use super::conditions::Conditions;
use super::sample::Sample;

/// Leads the names of the parts that describe the machine.
pub(super) const HOST: &str = "host";

/// Every single value under the path of its fields.
pub(super) type Parts = BTreeMap<String, Value>;

/// The graph and the plan are known by their digests.
pub(super) fn parts(conditions: &impl Serialize) -> Result<Parts, NativeV2CliError> {
    let mut conditions = serde_json::to_value(conditions)?;
    for document in ["graph", "runtimePlan"] {
        if let Some(value) = conditions.get_mut(document) {
            *value = value["digest"].take();
        }
    }
    let mut parts = Parts::new();
    collect_parts(String::new(), conditions, &mut parts);
    Ok(parts)
}

fn collect_parts(name: String, value: Value, parts: &mut Parts) {
    let Value::Object(fields) = value else {
        parts.insert(name, value);
        return;
    };
    for (field, value) in fields {
        let name = if name.is_empty() {
            field
        } else {
            format!("{name}.{field}")
        };
        collect_parts(name, value, parts);
    }
}

pub(super) fn names<'a>(all: impl IntoIterator<Item = &'a PartValues>) -> BTreeSet<&'a str> {
    all.into_iter()
        .flat_map(|values| values.keys().map(String::as_str))
        .collect()
}

/// The parts whose value Zeroshot does not know.
pub(super) fn unknown_parts(parts: &Parts) -> Vec<String> {
    parts
        .iter()
        .filter(|(name, value)| value.is_null() && null_is_unknown(name))
        .map(|(name, _)| name.clone())
        .collect()
}

fn null_is_unknown(part: &str) -> bool {
    let host = part
        .strip_prefix(HOST)
        .is_some_and(|rest| rest.starts_with('.'));
    host || Conditions::null_is_unknown(part)
}

/// What is known about one part of the conditions of one sample.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "value")]
pub(super) enum PartValue {
    Known(Value),
    Unknown,
    /// The models of an agent node that the run did not reach, so no model could answer.
    NotReached,
    /// Certainly not there, such as a node that only another graph has.
    Absent,
}

/// What is known about every part that exists for one sample.
pub(super) type PartValues = BTreeMap<String, PartValue>;

pub(super) fn part_values(parts: Parts) -> PartValues {
    let value = |name: &str, value: Value| match value {
        Value::Null if null_is_unknown(name) => PartValue::Unknown,
        value => PartValue::Known(value),
    };
    parts
        .into_iter()
        .map(|(name, part)| {
            let value = value(&name, part);
            (name, value)
        })
        .collect()
}

/// `None` when the conditions are unknown as a whole. The conditions alone do not tell a node that was
/// not reached from one whose models are unknown, but the breakdown of the run does.
pub(super) fn conditions(sample: &Sample) -> Result<Option<PartValues>, NativeV2CliError> {
    let Some(conditions) = &sample.conditions else {
        return Ok(None);
    };
    let mut values = part_values(parts(conditions)?);
    let nodes = sample.nodes.iter().flatten();
    for node in nodes.filter_map(|node| node.unreached()) {
        if let Some(value) = values.get_mut(&Conditions::resolved_models_part(node))
            && *value == PartValue::Unknown
        {
            *value = PartValue::NotReached;
        }
    }
    Ok(Some(values))
}

impl PartValue {
    /// `None` are conditions that are unknown as a whole.
    pub(super) fn of(values: Option<&PartValues>, name: &str) -> Self {
        let Some(values) = values else {
            return Self::Unknown;
        };
        values.get(name).cloned().unwrap_or(Self::Absent)
    }
}

/// Whether samples have the same value of one part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Agreement {
    Equal,
    Differs,
    /// Equal or not, because a value is unknown.
    Unconfirmed,
}

/// A part that exists for one sample and not for another differs, even if its value is unknown. A
/// node that was not reached agrees with everything, because no other model answered there.
pub(super) fn agreement(values: &[PartValue]) -> Agreement {
    let reached = || {
        values
            .iter()
            .filter(|value| **value != PartValue::NotReached)
    };
    let mut known = reached().filter(|value| matches!(value, PartValue::Known(_)));
    let first = known.next();
    let several = known.any(|value| Some(value) != first);
    let missing = reached().any(|value| *value == PartValue::Absent);
    let exists = reached().any(|value| *value != PartValue::Absent);
    if several || (missing && exists) {
        Agreement::Differs
    } else if values.contains(&PartValue::Unknown) {
        Agreement::Unconfirmed
    } else {
        Agreement::Equal
    }
}

#[cfg(test)]
#[path = "parts/tests.rs"]
mod tests;
