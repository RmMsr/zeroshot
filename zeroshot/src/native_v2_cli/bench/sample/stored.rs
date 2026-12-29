//! All stored samples of one scenario.
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::super::text::escape;
use super::{FOLDER, NativeV2CliError, RECORD, Sample, SampleFolder, invalid};

#[derive(Clone, Debug)]
pub(in super::super) struct StoredSample {
    /// Its folder.
    pub(in super::super) path: PathBuf,
    pub(in super::super) sample: Sample,
}

/// A record that this version cannot use. It takes no part in anything and is only named.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(in super::super) struct Unreadable {
    path: PathBuf,
    problem: String,
}

#[derive(Debug, Default)]
pub(in super::super) struct StoredSamples {
    /// Oldest first.
    pub(in super::super) samples: Vec<StoredSample>,
    pub(in super::super) unreadable: Vec<Unreadable>,
}

impl StoredSamples {
    /// Only reads. The folder can also hold samples of other repositories that have a scenario with
    /// this name; [`super::SampledScenario::digest`] tells them apart.
    pub(in super::super) fn read(
        state_root: &Path,
        scenario: &str,
    ) -> Result<Self, NativeV2CliError> {
        let folder = state_root.join(FOLDER).join(scenario);
        let failed = |error: std::io::Error| {
            invalid(&format!(
                "could not read the samples in {}: {error}; check the folder's permissions",
                folder.display()
            ))
        };
        let entries = match std::fs::read_dir(&folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            entries => entries.map_err(failed)?,
        };
        let mut stored = Self::default();
        for entry in entries {
            let path = entry.map_err(failed)?.path();
            // Without a record it is left over from an interrupted command.
            if path.is_dir() && !matches!(path.join(RECORD).try_exists(), Ok(false)) {
                stored.add(path);
            }
        }
        stored.samples.sort_by(|left, right| {
            let key = |stored: &StoredSample| stored.sample.started_at;
            key(left)
                .cmp(&key(right))
                .then_with(|| left.sample.id.cmp(&right.sample.id))
        });
        stored
            .unreadable
            .sort_by(|left, right| left.path.cmp(&right.path));
        Ok(stored)
    }

    fn add(&mut self, path: PathBuf) {
        let folder = SampleFolder { path };
        match folder.read() {
            Ok((_, sample)) => self.samples.push(StoredSample {
                path: folder.path,
                sample,
            }),
            Err(error) => self.unreadable.push(Unreadable {
                path: folder.path,
                problem: error.to_string(),
            }),
        }
    }

    /// For text output. A JSON document lists them itself.
    pub(in super::super) fn report_unreadable(&self) {
        for Unreadable { path, problem } in &self.unreadable {
            let path = path.to_string_lossy();
            eprintln!("zeroshot: skipped {}: {}", escape(&path), escape(problem));
        }
    }
}
