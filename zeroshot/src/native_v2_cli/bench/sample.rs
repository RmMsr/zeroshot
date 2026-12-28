//! The stored record of one measured benchmark run.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use openengine_cluster_protocol::{
    RunId, Sha256Digest, SourceRevisionId, TokenUsage, UnixTimestampMillis,
};
use serde::{Deserialize, Serialize};

use super::super::NativeV2CliError;
use super::conditions::{self, Conditions};
use super::delivery::Delivery;
use super::host::Host;
use super::super::support::{CommitPaths, cleanup_temporary, invalid, write_and_commit};
use crate::execution::platform::{FileAccess, private_directory, private_file};

#[path = "sample/measured.rs"]
mod measured;
pub(super) use measured::{Cost, Measured, Node, RunTime, total_usage};

pub(super) const SCHEMA: &str = "zeroshot.benchmark-sample/v1";
pub(super) const FOLDER: &str = "benchmarks";
const RECORD: &str = "sample.json";
const PATCH: &str = "result.patch";

/// `conditions`, `fingerprint`, `host`, `delivery` and the fields from `loop_iterations` to `nodes`
/// came after the first version of this format. A sample from before then lacks them, which reads as
/// unknown, except for the delivery: nothing was delivered then.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Sample {
    pub(super) schema: String,
    pub(super) id: String,
    pub(super) scenario: SampledScenario,
    pub(super) started_at: UnixTimestampMillis,
    pub(super) role: Role,
    /// Name of the experiment, only for that role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) experiment: Option<String>,
    pub(super) tags: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "conditions::stored")]
    pub(super) conditions: Option<Conditions>,
    /// See [`Conditions::fingerprint`]. It says nothing about a sample whose conditions are unknown.
    #[serde(default)]
    pub(super) fingerprint: Option<Sha256Digest>,
    #[serde(default)]
    pub(super) host: Option<Host>,
    pub(super) outcome: Outcome,
    /// From the submission of the run to its observed end, plus the time of the delivery.
    pub(super) wall_time_ms: u64,
    /// Null when the run reported no usage, which differs from zero tokens.
    pub(super) token_usage: Option<TokenUsage>,
    /// Loop rounds after the first one, over all loops and visits. Null when unknown.
    pub(super) retries: Option<u64>,
    /// Loop rounds, the first of each visit included.
    #[serde(default)]
    pub(super) loop_iterations: Option<u64>,
    #[serde(default)]
    pub(super) executions: Option<u64>,
    /// Executions that repeat a failed attempt. They are no loop rounds, so `retries` has none.
    #[serde(default)]
    pub(super) attempt_retries: Option<u64>,
    #[serde(default)]
    pub(super) time: Option<RunTime>,
    /// Left out when no harness stated a cost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) cost: Option<Cost>,
    /// Executable nodes and loops in graph order.
    #[serde(default)]
    pub(super) nodes: Option<Vec<Node>>,
    pub(super) run_id: RunId,
    /// The local branch. Null together with `head_commit` when the result could not be collected.
    pub(super) branch: Option<String>,
    pub(super) head_commit: Option<SourceRevisionId>,
    /// What came of the requested level, which is one of the conditions.
    #[serde(default)]
    pub(super) delivery: Delivery,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct SampledScenario {
    pub(super) name: String,
    /// See [`super::scenario::Scenario::digest`].
    pub(super) digest: Sha256Digest,
    pub(super) start_commit: SourceRevisionId,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Role {
    Baseline,
    Experiment,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case", tag = "status")]
pub(super) enum Outcome {
    Succeeded {},
    Failed { reason: String },
}

/// The private folder of one sample. It counts as a sample once the record is in it.
pub(super) struct SampleFolder {
    path: PathBuf,
}

impl SampleFolder {
    pub(super) fn create(
        state_root: &Path,
        scenario: &str,
        id: &str,
    ) -> Result<Self, NativeV2CliError> {
        let path = state_root.join(FOLDER).join(scenario).join(id);
        private_directory(&path).map_err(|error| {
            invalid(&format!(
                "could not create the sample folder {}: {error}; check the folder's permissions \
                 and free space",
                path.display()
            ))
        })?;
        Ok(Self { path })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn patch(&self) -> PathBuf {
        self.path.join(PATCH)
    }

    /// Creates or replaces the record at once. It follows the patch, so a folder with a record is
    /// complete, except that only a second record has the delivery.
    pub(super) fn store(&self, sample: &Sample) -> Result<(), NativeV2CliError> {
        let mut contents = serde_json::to_vec_pretty(sample)?;
        contents.push(b'\n');
        let destination = self.path.join(RECORD);
        let temporary = self.path.join(format!("{RECORD}.tmp"));
        let written = private_file(&temporary, FileAccess::CreateNew)
            .map_err(NativeV2CliError::Output)
            .and_then(|file| {
                write_and_commit(
                    file,
                    &contents,
                    CommitPaths {
                        temporary: &temporary,
                        destination: &destination,
                        parent: &self.path,
                    },
                )
            });
        cleanup_temporary(written, &temporary).map_err(|error| {
            invalid(&format!(
                "could not store the sample {}: {error}; check the folder's permissions and free \
                 space",
                destination.display()
            ))
        })
    }
}

#[cfg(test)]
#[path = "sample/tests.rs"]
mod tests;
