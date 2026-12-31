//! What `bench run` and `bench grade` tell while they work.
use std::io::Write;
use std::path::{Path, PathBuf};

use openengine_cluster_protocol::{RunId, RunSubmitResult};
use serde::Serialize;
use serde_json::{Value, json};

use crate::native_v2_cli::execution::RunObserver;
use crate::native_v2_cli::{CliRunWatchEventNotification, NativeV2CliError};

/// A part of the work that is told when it starts.
#[derive(Serialize)]
#[serde(
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    tag = "stage"
)]
pub(super) enum Stage<'a> {
    Warmup,
    Measured,
    Delivery {
        sample_id: &'a str,
        branch: &'a str,
        /// Without credentials.
        remote: &'a str,
    },
    Grading {
        sample_id: &'a str,
    },
}

impl Stage<'_> {
    /// Marks the events of the runs that are not the measured one.
    fn label(&self) -> Option<&'static str> {
        match self {
            Self::Warmup => Some("warmup"),
            Self::Grading { .. } => Some("grading"),
            Self::Measured | Self::Delivery { .. } => None,
        }
    }
}

#[derive(Serialize)]
struct StageStarted<'a> {
    event: &'static str,
    #[serde(flatten)]
    stage: &'a Stage<'a>,
}

/// A line as `zeroshot run` writes it, and the stage unless it belongs to the measured run.
#[derive(Serialize)]
struct RunLine<'a, T> {
    #[serde(flatten)]
    line: &'a T,
    #[serde(skip_serializing_if = "Option::is_none")]
    stage: Option<&'static str>,
}

enum Output<'a> {
    /// `bench run`: one JSON object per line.
    Stream {
        /// Must not wait for its reader before it is flushed.
        writer: &'a mut (dyn Write + 'a),
        /// Nothing is written after it.
        failure: Option<std::io::Error>,
        /// The folder of the stored sample, once its line was due.
        stored: Option<PathBuf>,
    },
    /// `bench grade`: text on stderr, because stdout holds only its answer.
    Text,
}

/// Telling never fails: a reader that has gone away must not cost the benchmark its sample.
pub(super) struct Progress<'a> {
    output: Output<'a>,
    /// Of the current stage.
    label: Option<&'static str>,
}

impl<'a> Progress<'a> {
    pub(super) fn stream(writer: &'a mut (dyn Write + 'a)) -> Self {
        Self::new(Output::Stream {
            writer,
            failure: None,
            stored: None,
        })
    }

    pub(super) fn text() -> Self {
        Self::new(Output::Text)
    }

    fn new(output: Output<'a>) -> Self {
        Self {
            output,
            label: None,
        }
    }

    pub(super) fn started(&mut self, stage: &Stage<'_>) {
        self.label = stage.label();
        match (&self.output, stage) {
            (Output::Stream { .. }, _) => self.write(&StageStarted {
                event: "stage_started",
                stage,
            }),
            (Output::Text, Stage::Grading { sample_id }) => {
                eprintln!("zeroshot: grading sample {sample_id}");
            }
            // `bench grade` has no other stage.
            (Output::Text, _) => {}
        }
    }

    pub(super) fn submitted(&mut self, receipt: &RunSubmitResult) {
        match self.output {
            Output::Stream { .. } => self.write_run_line(receipt),
            Output::Text => {
                let id = receipt.run_id.as_str();
                eprintln!("zeroshot: run {id} started; follow it with `zeroshot watch {id}`");
            }
        }
    }

    /// The last line of `bench run`.
    pub(super) fn sample(&mut self, folder: &Path, record: &Value) {
        if let Output::Stream { stored, .. } = &mut self.output {
            *stored = Some(folder.to_owned());
        }
        self.write(&json!({ "path": folder, "sample": record }));
    }

    /// Waits until everything is written. Ends the command with the first write error, unless it has a
    /// problem of its own. The write error is on stderr in any case.
    pub(super) fn finish<T>(
        &mut self,
        result: Result<T, NativeV2CliError>,
    ) -> Result<T, NativeV2CliError> {
        self.try_stream(|writer| writer.flush());
        let value = result?;
        let Output::Stream {
            failure, stored, ..
        } = &mut self.output
        else {
            return Ok(value);
        };
        let Some(error) = failure.take() else {
            return Ok(value);
        };
        let error = match stored {
            Some(folder) => std::io::Error::new(
                error.kind(),
                format!("{error}; the sample is stored in {}", folder.display()),
            ),
            None => error,
        };
        Err(error.into())
    }

    fn write_run_line(&mut self, line: &impl Serialize) {
        let stage = self.label;
        self.write(&RunLine { line, stage });
    }

    /// Hands on the whole line at once, without a flush that would wait for the reader.
    fn write(&mut self, line: &impl Serialize) {
        self.try_stream(|writer| {
            let mut bytes = serde_json::to_vec(line)?;
            bytes.push(b'\n');
            writer.write_all(&bytes)
        });
    }

    /// Does nothing after the first error, which it tells and keeps.
    fn try_stream(&mut self, step: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {
        let Output::Stream {
            writer, failure, ..
        } = &mut self.output
        else {
            return;
        };
        if failure.is_some() {
            return;
        }
        if let Err(error) = step(writer) {
            eprintln!(
                "zeroshot: could not write to stdout: {error}; nothing more is written there, but \
                 the benchmark is not affected"
            );
            *failure = Some(error);
        }
    }
}

impl RunObserver for Progress<'_> {
    fn event(&mut self, event: &CliRunWatchEventNotification) {
        self.write_run_line(event);
    }

    fn incomplete(&mut self, run_id: &RunId, problem: Option<&NativeV2CliError>) {
        if matches!(self.output, Output::Text) {
            return;
        }
        let reason = problem.map_or_else(String::new, |problem| format!(": {problem}"));
        eprintln!(
            "zeroshot: the events of run {} on stdout are incomplete{reason}",
            run_id.as_str()
        );
    }
}

#[cfg(test)]
#[path = "progress/tests.rs"]
mod tests;
