//! The stored record of one grading, and the comparison of two grader configurations.
use openengine_cluster_protocol::{RunId, ScriptCommand, Sha256Digest, TokenUsage, UnixTimestampMillis};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::super::NativeV2CliError;
use super::conditions::{Conditions, TARGET};
use super::digest::sorted_digest;
use super::host::Host;
use super::parts::{
    Agreement, PartValue, PartValues, agreement, condition_values, names, part_values, parts,
};
use super::sample::Cost;

/// Everything about the grader is in here and never in the measurements of the sample.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Grading {
    pub(super) id: String,
    pub(super) started_at: UnixTimestampMillis,
    pub(super) kind: GraderKind,
    pub(super) conditions: GradingConditions,
    /// Digest of `conditions`. Quality results are comparable only when it is equal.
    pub(super) fingerprint: Sha256Digest,
    pub(super) host: Host,
    /// Time of the command or of the run, without the preparation of the checkout.
    pub(super) wall_time_ms: u64,
    /// Null when the grader's run reported no usage, which differs from zero tokens.
    pub(super) token_usage: Option<TokenUsage>,
    /// Left out when no harness stated a cost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) cost: Option<Cost>,
    /// Only a review is a run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) run_id: Option<RunId>,
    pub(super) result: GradingResult,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum GraderKind {
    Check,
    Review,
}

/// The full configuration of the grader with its resolved versions.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub(super) enum GradingConditions {
    Check(CheckConditions),
    Review(Box<Conditions>),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct CheckConditions {
    zeroshot_version: String,
    target: String,
    pub(super) command: ScriptCommand,
}

/// Chooses by the field that only a check has, so an error names what is wrong with the right one.
impl<'de> Deserialize<'de> for GradingConditions {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if value.get("command").is_some() {
            serde_json::from_value(value).map(Self::Check)
        } else {
            serde_json::from_value(value).map(Self::Review)
        }
        .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case", tag = "status")]
pub(super) enum GradingResult {
    Passed {
        #[serde(rename = "exitCode")]
        exit_code: i32,
    },
    Failed {
        /// Null when a signal ended the command.
        #[serde(rename = "exitCode")]
        exit_code: Option<i32>,
    },
    Reviewed {
        high: u64,
        medium: u64,
        low: u64,
    },
    /// The grader started but said nothing about the quality.
    NotGraded {
        reason: String,
    },
}

impl GradingResult {
    /// Why there is no quality result.
    pub(super) fn problem(&self) -> Option<&str> {
        match self {
            Self::NotGraded { reason } => Some(reason),
            _ => None,
        }
    }
}

impl CheckConditions {
    pub(super) fn new(command: ScriptCommand) -> Self {
        Self {
            zeroshot_version: env!("CARGO_PKG_VERSION").to_owned(),
            target: TARGET.to_owned(),
            command,
        }
    }
}

/// One part of a grader configuration that was not, or not certainly, the same again.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Difference {
    part: String,
    recorded: Value,
    used: Value,
}

impl GradingConditions {
    pub(super) fn kind(&self) -> GraderKind {
        match self {
            Self::Check(_) => GraderKind::Check,
            Self::Review(_) => GraderKind::Review,
        }
    }

    /// Equal for gradings by the same configuration. For a review that includes the models that
    /// answered, see [`Conditions::fingerprint`]: when an agent of the reviewer was not reached, or its
    /// models are unknown, the same configuration gets another fingerprint.
    pub(super) fn fingerprint(&self) -> Result<Sha256Digest, NativeV2CliError> {
        sorted_digest(self)
    }

    /// What is known about every part.
    pub(super) fn values(&self) -> Result<PartValues, NativeV2CliError> {
        match self {
            Self::Check(check) => Ok(part_values(parts(check)?)),
            Self::Review(review) => condition_values(review),
        }
    }

    /// What differs in `used`, sorted by part. A value that Zeroshot does not know counts as
    /// different, also when it is unknown on both sides. So does an effort that is left to the harness,
    /// unless the rest of the node confirms it.
    pub(super) fn differences(&self, used: &Self) -> Result<Vec<Difference>, NativeV2CliError> {
        let (recorded, used) = (self.values()?, used.values()?);
        let both = [&recorded, &used];
        let differing = names(both)
            .into_iter()
            .filter(|part| agreement(&both, part) != Agreement::Equal);
        differing
            .map(|part| {
                Ok(Difference {
                    part: part.to_owned(),
                    recorded: written(recorded.get(part))?,
                    used: written(used.get(part))?,
                })
            })
            .collect()
    }
}

/// The plain value, or null when it is unknown. An effort that is not set is neither.
fn written(value: Option<&PartValue>) -> Result<Value, NativeV2CliError> {
    match value {
        None | Some(PartValue::Unknown | PartValue::NotReached | PartValue::Absent) => {
            Ok(Value::Null)
        }
        Some(PartValue::Known(value)) => Ok(value.clone()),
        Some(unset @ (PartValue::HarnessDefault | PartValue::ReasoningNotEnabled)) => {
            Ok(serde_json::to_value(unset)?)
        }
    }
}

#[cfg(test)]
#[path = "grading/tests.rs"]
mod tests;
