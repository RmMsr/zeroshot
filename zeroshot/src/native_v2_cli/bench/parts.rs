//! Conditions as single named parts, to name those that differ.
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use super::super::NativeV2CliError;
use super::conditions::Conditions;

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

pub(super) fn names<'a>(all: impl IntoIterator<Item = &'a Parts>) -> BTreeSet<&'a str> {
    all.into_iter()
        .flat_map(|parts| parts.keys().map(String::as_str))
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
    /// Certainly not there, such as a node that only another graph has.
    Absent,
}

impl PartValue {
    /// `None` are conditions that are unknown as a whole.
    pub(super) fn of(parts: Option<&Parts>, name: &str) -> Self {
        let Some(parts) = parts else {
            return Self::Unknown;
        };
        match parts.get(name) {
            None => Self::Absent,
            Some(Value::Null) if null_is_unknown(name) => Self::Unknown,
            Some(value) => Self::Known(value.clone()),
        }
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

/// A part that exists for one sample and not for another differs, even if its value is unknown.
pub(super) fn agreement(values: &[PartValue]) -> Agreement {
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

#[cfg(test)]
#[path = "parts/tests.rs"]
mod tests;
