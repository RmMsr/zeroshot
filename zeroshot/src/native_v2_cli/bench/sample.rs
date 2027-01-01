//! The stored record of one measured benchmark run.
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use openengine_cluster_protocol::{
    RunId, Sha256Digest, SourceRevisionId, TokenUsage, UnixTimestampMillis,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::{NativeV2CliError, execution};
use super::conditions::{self, Conditions};
use super::delivery::Delivery;
use super::grading::Grading;
use super::host::Host;
use super::super::support::{
    CommitPaths, cleanup_temporary, invalid, remove_abandoned_temporaries, write_and_commit,
};
use crate::execution::platform::{FileAccess, private_directory, private_file};

#[path = "sample/measured.rs"]
mod measured;
#[path = "sample/stored.rs"]
mod stored;
pub(super) use measured::{Cost, Measured, Node, RunTime, total_usage};
pub(super) use stored::{StoredSample, StoredSamples, Unreadable};

pub(super) const SCHEMA: &str = "zeroshot.benchmark-sample/v1";
pub(super) const FOLDER: &str = "benchmarks";
const RECORD: &str = "sample.json";
const PATCH: &str = "result.patch";
/// The record is replaced as a whole, so its own file cannot carry the lock.
const LOCK: &str = "sample.lock";

/// `conditions`, `fingerprint`, `host`, `delivery` and the fields from `loop_iterations` to `nodes`
/// came after the first version of this format. A sample from before then lacks them, which reads as
/// unknown, except for the delivery: nothing was delivered then. `gradings` came after them and is left
/// out when there are none. The resolved models of the nodes in `conditions` came last. A record without
/// them reads as unknown there and keeps the fingerprint that it has.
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
    /// In the order in which they were stored. No other field contains anything of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) gradings: Vec<Grading>,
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

    /// The folder of the sample `id`, whatever its scenario. `None` when there is none.
    pub(super) fn find(state_root: &Path, id: &str) -> Result<Option<Self>, NativeV2CliError> {
        let samples = state_root.join(FOLDER);
        let failed = |error: std::io::Error| {
            invalid(&format!(
                "could not read the samples in {}: {error}; check the folder's permissions",
                samples.display()
            ))
        };
        let scenarios = match std::fs::read_dir(&samples) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            scenarios => scenarios.map_err(failed)?,
        };
        for scenario in scenarios {
            let path = scenario.map_err(failed)?.path().join(id);
            if path.is_dir() {
                return Ok(Some(Self { path }));
            }
        }
        Ok(None)
    }

    pub(super) fn is_complete(&self) -> bool {
        self.path.join(RECORD).exists()
    }

    /// The record as it is stored, and what this version understands of it.
    pub(super) fn read(&self) -> Result<(Value, Sample), NativeV2CliError> {
        let path = self.path.join(RECORD);
        let record: Value = execution::read_json("benchmark sample", &path)?;
        let sample = Sample::deserialize(&record).map_err(|error| {
            invalid(&format!(
                "could not understand the sample {}: {error}; if a newer version of Zeroshot \
                 stored it, update with `zeroshot update`",
                path.display()
            ))
        })?;
        Ok((record, sample))
    }

    /// Creates the record, or replaces it with more about the same run. It follows the patch, so a
    /// folder with a record is complete, except that only a second record has the delivery. Another
    /// command may have graded the sample in between, which stays. Answers with the whole record.
    pub(super) fn store(&self, sample: &mut Sample) -> Result<Value, NativeV2CliError> {
        let _lock = self.lock()?;
        if self.is_complete() {
            sample.gradings = self.read()?.1.gradings;
        }
        let record = serde_json::to_value(&*sample)?;
        self.write(sample)?;
        Ok(record)
    }

    /// Adds a grading and answers with the whole record. Everything else in it stays as it is stored,
    /// also what this version reads as unknown.
    pub(super) fn append(&self, grading: &Grading) -> Result<Value, NativeV2CliError> {
        let _lock = self.lock()?;
        let (mut record, _) = self.read()?;
        let grading = serde_json::to_value(grading)?;
        match record.get_mut("gradings").and_then(Value::as_array_mut) {
            Some(gradings) => gradings.push(grading),
            None => record["gradings"] = json!([grading]),
        }
        self.write(&record)?;
        Ok(record)
    }

    /// Held until the answer is dropped.
    fn lock(&self) -> Result<File, NativeV2CliError> {
        let path = self.path.join(LOCK);
        private_file(&path, FileAccess::ReadWrite)
            .and_then(|file| fs2::FileExt::lock_exclusive(&file).map(|()| file))
            .map_err(|error| {
                invalid(&format!(
                    "could not lock the sample with {}: {error}; check the folder's permissions",
                    path.display()
                ))
            })
    }

    /// Only for the holder of the lock.
    fn write(&self, record: &impl Serialize) -> Result<(), NativeV2CliError> {
        let mut contents = serde_json::to_vec_pretty(record)?;
        contents.push(b'\n');
        let destination = self.path.join(RECORD);
        // A command that was killed while it wrote may have left its file behind.
        let _ = remove_abandoned_temporaries(&self.path, RECORD);
        let temporary = self
            .path
            .join(format!("{RECORD}.{}.tmp", uuid::Uuid::now_v7()));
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
