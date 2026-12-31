//! One grading of a stored result in a clean checkout.
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use openengine_cluster_protocol::{SourceRevisionId, TokenCount, TokenUsage};
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use super::{FINDINGS, PreparedCheck, PreparedGrader, PreparedReview, SEVERITY, in_checkout};
use crate::execution::WorkspaceAccessMode;
use crate::execution::driver::{DriverCancellation, WorkspaceCapability};
use crate::execution::process::{
    LocalProcessRunner, ProcessLaunchEvidence, ProcessSession, ProcessSessionCommand,
    ProcessSessionOutput, ProcessOutputChunk,
};
use crate::native_v2_cli::bench::checkout::{Checkout, StoredResult};
use crate::native_v2_cli::bench::grading::{CheckConditions, Grading, GradingConditions, GradingResult};
use crate::native_v2_cli::bench::host::Host;
use crate::native_v2_cli::bench::local_run::{EndedRun, FORCE_STOPPED, Interrupt, Session, remove};
use crate::native_v2_cli::bench::place::Place;
use crate::native_v2_cli::bench::progress::Stage;
use crate::native_v2_cli::bench::sample::{Measured, Outcome};
use crate::native_v2_cli::{NativeV2CliBackend, NativeV2CliError};
use crate::native_v2_runner::conversations::process_cwd;

const INTERRUPTED: &str = "interrupted";

/// The result to grade.
pub(in crate::native_v2_cli::bench) struct Subject<'a> {
    pub(in crate::native_v2_cli::bench) place: &'a Place,
    pub(in crate::native_v2_cli::bench) sample: &'a str,
    pub(in crate::native_v2_cli::bench) start: &'a SourceRevisionId,
    pub(in crate::native_v2_cli::bench) patch: &'a Path,
    /// The commit that the run's result was collected as.
    pub(in crate::native_v2_cli::bench) head: Option<&'a SourceRevisionId>,
}

impl PreparedGrader {
    /// Grades the result once. An error means that the grader did not start.
    pub(in crate::native_v2_cli::bench) async fn grade<B: NativeV2CliBackend>(
        &self,
        subject: &Subject<'_>,
        session: &mut Session<'_, B>,
    ) -> Result<Grading, NativeV2CliError> {
        let Subject {
            place,
            sample,
            start,
            patch,
            head,
        } = *subject;
        let stage = Stage::Grading { sample_id: sample };
        session.progress.started(&stage);
        let checkout = Checkout::reserve(&place.checkouts)?;
        let stored = StoredResult {
            repository: &place.root,
            start,
            patch,
            head,
        };
        let filled = checkout.fill_result(&stored);
        let result = match session.interrupt.or(filled).await {
            Ok(result) => result,
            Err(error) => {
                remove(&checkout);
                return Err(error);
            }
        };
        match self {
            Self::Check(check) => check.grade(place, checkout, &mut session.interrupt).await,
            Self::Review(review) => {
                let request = review.request_for(start, &result);
                let run = session.perform(&request, checkout).await?;
                review.graded(place, run, session).await
            }
        }
    }
}

/// How a check ended.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Checked {
    pub(super) result: GradingResult,
    /// No process of the command can write to the checkout any more.
    pub(super) stopped: bool,
}

impl Checked {
    fn not_graded(reason: String) -> Self {
        Self {
            result: GradingResult::NotGraded { reason },
            stopped: true,
        }
    }

    fn unconfirmed(problem: &str) -> Self {
        Self {
            result: GradingResult::NotGraded {
                reason: format!("could not confirm that the command has ended: {problem}"),
            },
            stopped: false,
        }
    }

    /// `interrupted` says that this command wanted to stop the check. Its processes may have ended
    /// by themselves at that moment, and then `output` does not count as cancelled.
    pub(super) fn from_output(output: ProcessSessionOutput, interrupted: bool) -> Self {
        if !output.cleanup.proves_tree_empty() {
            let problem = output.post_launch_error;
            return Self::unconfirmed(problem.as_deref().unwrap_or("its processes may still run"));
        }
        if output.cancelled || (interrupted && output.exit_code != Some(0)) {
            return Self::not_graded(INTERRUPTED.to_owned());
        }
        // The command was stopped because of this, so its exit code says nothing.
        if let Some(problem) = output.post_launch_error {
            return Self::not_graded(problem);
        }
        Self {
            result: match output.exit_code {
                Some(0) => GradingResult::Passed { exit_code: 0 },
                exit_code => GradingResult::Failed { exit_code },
            },
            stopped: true,
        }
    }
}

impl PreparedCheck {
    async fn grade(
        &self,
        place: &Place,
        checkout: Checkout,
        interrupt: &mut Interrupt<'_>,
    ) -> Result<Grading, NativeV2CliError> {
        if let Err(error) = interrupt.or(std::future::ready(Ok(()))).await {
            remove(&checkout);
            return Err(error);
        }
        let started_at = crate::native_v2_runner::current_timestamp();
        let clock = Instant::now();
        let checked = self.run(&checkout, interrupt).await;
        let wall_time_ms = u64::try_from(clock.elapsed().as_millis()).unwrap_or(u64::MAX);
        if checked.stopped {
            remove(&checkout);
        } else {
            eprintln!(
                "zeroshot: the command of the grader may still be active; its checkout stays at {}",
                checkout.path().display()
            );
        }
        let conditions = GradingConditions::Check(CheckConditions::new(self.command.clone()));
        Ok(Grading {
            id: uuid::Uuid::now_v7().to_string(),
            started_at,
            kind: conditions.kind(),
            fingerprint: conditions.fingerprint()?,
            conditions,
            host: Host::describe(&place.state_root),
            wall_time_ms,
            token_usage: Some(no_tokens()),
            cost: None,
            run_id: None,
            result: checked.result,
        })
    }

    async fn run(&self, checkout: &Checkout, interrupt: &mut Interrupt<'_>) -> Checked {
        let argv = self.command.as_slice();
        // On Windows a script does not start in, or from, the path that canonicalization gives.
        let folder = PathBuf::from(process_cwd(checkout.path()));
        // Not every system looks for a relative program in the folder where the command starts.
        let program = in_checkout(&argv[0], &folder).map_or_else(
            || argv[0].clone(),
            |program| program.to_string_lossy().into_owned(),
        );
        let command = ProcessSessionCommand {
            program,
            argv: argv[1..].to_vec(),
            environment: self.environment.clone(),
            workspace: WorkspaceCapability {
                current_dir: folder,
                mode: WorkspaceAccessMode::ReadWrite,
            },
            deadline: None,
        };
        // The sender lives until the end, because without it the command counts as cancelled.
        let (cancel, cancelled) = watch::channel(false);
        let (stderr, errors) = mpsc::channel(1);
        let opened = LocalProcessRunner::new()
            .open_with_stderr(command, DriverCancellation::new(cancelled), stderr)
            .await;
        let process = match opened {
            Ok(process) => process,
            Err(error) if error.launch_evidence() == ProcessLaunchEvidence::MayHaveStarted => {
                return Checked::unconfirmed(&error.to_string());
            }
            Err(error) => {
                return Checked::not_graded(format!("could not start the command: {error}"));
            }
        };
        let ended = follow(process, errors);
        tokio::pin!(ended);
        let mut interrupted = false;
        let output = tokio::select! {
            biased;
            () = interrupt.wait() => {
                eprintln!("zeroshot: interrupted; stopping the command of the grader");
                interrupted = true;
                cancel.send_replace(true);
                ended.await
            }
            output = &mut ended => output,
        };
        match output {
            Ok(output) => Checked::from_output(output, interrupted),
            Err(problem) => Checked::unconfirmed(&problem),
        }
    }
}

/// Passes on what the command writes until it has ended. Stdout of this process holds only
/// JSON of its own, so everything goes to stderr.
async fn follow(
    mut process: ProcessSession,
    mut errors: mpsc::Receiver<Option<ProcessOutputChunk>>,
) -> Result<ProcessSessionOutput, String> {
    // A command that has already ended needs no end of its input.
    let _ = process.close_stdin().await;
    let mut stdout = process.detach_stdout();
    let (output, (), ()) = tokio::join!(
        process.wait(),
        async {
            while let Some(chunk) = stdout.recv().await {
                pass_on(chunk.as_slice());
            }
        },
        async {
            while let Some(Some(chunk)) = errors.recv().await {
                pass_on(chunk.as_slice());
            }
        },
    );
    output.map_err(|error| error.to_string())
}

/// Nobody may be reading, which is no reason to stop the command.
fn pass_on(bytes: &[u8]) {
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_all(bytes).and_then(|()| stderr.flush());
}

/// A check uses no model, so its usage is known and complete.
fn no_tokens() -> TokenUsage {
    TokenUsage {
        input_tokens: TokenCount::default(),
        output_tokens: TokenCount::default(),
        cache_read_input_tokens: Some(TokenCount::default()),
        cache_creation_input_tokens: Some(TokenCount::default()),
        complete: true,
    }
}

impl PreparedReview {
    async fn graded<B: NativeV2CliBackend>(
        &self,
        place: &Place,
        run: EndedRun,
        session: &Session<'_, B>,
    ) -> Result<Grading, NativeV2CliError> {
        let id = run.run_id.as_str();
        if run.end.stopped {
            remove(&run.checkout);
        } else {
            eprintln!(
                "zeroshot: grader run {id} may still be active; stop it with `zeroshot force-stop \
                 {id}`. Its checkout stays at {}",
                run.checkout.path().display()
            );
        }
        let conditions = session
            .conditions(&self.planned, &run.run_id, run.end.breakdown.as_ref())
            .await;
        let conditions = GradingConditions::Review(Box::new(conditions));
        let result = match run.end.outcome {
            Outcome::Succeeded {} => counted(&run.end.output),
            Outcome::Failed { reason } => GradingResult::NotGraded {
                reason: if session.interrupt.received() && reason == FORCE_STOPPED {
                    INTERRUPTED.to_owned()
                } else {
                    reason
                },
            },
        };
        let wall_time_ms = u64::try_from(run.wall_time.as_millis()).unwrap_or(u64::MAX);
        Ok(Grading {
            id: uuid::Uuid::now_v7().to_string(),
            started_at: run.started_at,
            kind: conditions.kind(),
            fingerprint: conditions.fingerprint()?,
            conditions,
            host: Host::describe(&place.state_root),
            wall_time_ms,
            token_usage: run.end.token_usage,
            cost: Measured::new(run.end.breakdown, wall_time_ms).cost,
            run_id: Some(run.run_id),
            result,
        })
    }
}

/// Counts the findings per severity. The type of the output was checked before the run.
pub(super) fn counted(output: &Value) -> GradingResult {
    let (mut high, mut medium, mut low) = (0, 0, 0);
    let findings = output[FINDINGS].as_array();
    for finding in findings.into_iter().flatten() {
        match finding[SEVERITY].as_str() {
            Some("high") => high += 1,
            Some("medium") => medium += 1,
            Some("low") => low += 1,
            _ => return unexpected_output(),
        }
    }
    if findings.is_none() {
        return unexpected_output();
    }
    GradingResult::Reviewed { high, medium, low }
}

fn unexpected_output() -> GradingResult {
    GradingResult::NotGraded {
        reason: "unexpected_output".to_owned(),
    }
}
