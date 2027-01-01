//! One local run in an isolated checkout, from its submission to its confirmed end. The measured
//! run of a benchmark and the run of a review grader are both followed here.
use std::collections::BTreeMap;
use std::path::Path;
use std::pin::Pin;
use std::time::Duration;

use openengine_cluster_protocol::{
    RunForceParams, RunId, RunStatus, RunStatusParams, SourceRevisionId, TerminalResult,
    TokenUsage, UnixTimestampMillis,
};
use serde_json::Value;
use tokio::time::Instant;

use super::checkout::Checkout;
use super::conditions::Conditions;
use super::delivery::{DeliveryLevel, reason};
use super::place::Place;
use super::progress::Progress;
use super::sample::{Outcome, total_usage};
use crate::native_v2_cli::execution::{ObservedEnd, RunEnd, another_run, wait_for_run_end};
use crate::native_v2_cli::local::native_forge::{self, LocalLogins};
use crate::native_v2_cli::support::invalid;
use crate::native_v2_cli::{
    CliRunStatus, DetachSignal, NamedRunSource, NativeV2CliBackend, NativeV2CliError,
    PreparedRunRequest,
};
use crate::native_v2_local::{
    capture_local_native_environment, check_lane_versions, local_resolved_source,
};
use crate::native_v2_observability::history::breakdown::RunBreakdown;
use crate::v2_run_ledger::RunLedgerError;

const STOP_ATTEMPTS: usize = 3;
const STOP_RETRY_DELAY: Duration = Duration::from_secs(2);
/// The reason that the engine records for a force-stopped run.
pub(super) const FORCE_STOPPED: &str = "force_stopped";
const CONTROLLER_LOST: &str = "controller_lost";

/// The caller's interrupt signal. It arrives once and stays received.
pub(super) struct Interrupt<'a> {
    signal: Option<Pin<Box<dyn Future<Output = ()> + Send + 'a>>>,
    /// Says what an interrupt prevents now.
    problem: &'static str,
}

impl<'a> Interrupt<'a> {
    pub(super) fn new(signal: &'a mut impl DetachSignal, problem: &'static str) -> Self {
        Self {
            signal: Some(signal.wait()),
            problem,
        }
    }

    /// From here on an interrupt prevents something else.
    pub(super) fn now_prevents(&mut self, problem: &'static str) {
        self.problem = problem;
    }

    fn error(&self) -> NativeV2CliError {
        NativeV2CliError::Local(self.problem.to_owned())
    }

    pub(super) async fn wait(&mut self) {
        if let Some(signal) = &mut self.signal {
            signal.await;
            self.signal = None;
        }
    }

    /// Work that may be dropped at any point.
    pub(super) async fn or<T>(
        &mut self,
        work: impl Future<Output = Result<T, NativeV2CliError>>,
    ) -> Result<T, NativeV2CliError> {
        tokio::select! {
            biased;
            () = self.wait() => Err(self.error()),
            result = work => result,
        }
    }

    pub(super) fn check(&self) -> Result<(), NativeV2CliError> {
        if self.received() {
            return Err(self.error());
        }
        Ok(())
    }

    pub(super) fn received(&self) -> bool {
        self.signal.is_none()
    }
}

/// An admitted run that is to be measured, or to grade.
pub(super) struct PreflightRequest<'a> {
    pub(super) run: PreparedRunRequest,
    pub(super) place: &'a Place,
    pub(super) start: &'a SourceRevisionId,
    pub(super) delivery: DeliveryLevel,
}

/// A run without the problems that would otherwise appear only when it starts, which can be after
/// another long run.
pub(super) struct Preflight {
    pub(super) run: PreparedRunRequest,
    /// Without the facts that only the controller of a run knows.
    pub(super) planned: Conditions,
    /// What the harnesses get to see of the user's environment.
    pub(super) environment: BTreeMap<String, String>,
}

impl Preflight {
    pub(super) async fn pass(request: PreflightRequest<'_>) -> Result<Self, NativeV2CliError> {
        let PreflightRequest {
            mut run,
            place,
            start,
            delivery,
        } = request;
        let environment = capture_local_native_environment(&place.directory).map_err(unusable)?;
        check_lane_versions(&run.intent.runtime, &environment, &place.root, None)
            .await
            .map_err(unusable)?;
        identify_source(&mut run, &place.root, start)?;
        let logins = LocalLogins {
            environment: &environment,
            invoking_directory: &place.directory,
            workspace: &place.root,
            state_root: &place.state_root,
        };
        native_forge::check_connections(&run, logins)
            .await
            .map_err(|error| {
                invalid(&format!(
                    "{}; export the variables that the runtime plan lists for the connection, or \
                     save it under exactly this name with `zeroshot connection set NAME --field \
                     VARIABLE`",
                    reason(error)
                ))
            })?;
        Ok(Self {
            planned: Conditions::planned(&run.intent, delivery)?,
            run,
            environment,
        })
    }
}

fn unusable(error: impl std::fmt::Display) -> NativeV2CliError {
    invalid(&error.to_string())
}

/// The run works in a checkout without a remote, but it is a run of the user's repository. The
/// source, or the checkout's path when a normal run has none, selects the same Active Memory.
fn identify_source(
    request: &mut PreparedRunRequest,
    root: &Path,
    start: &SourceRevisionId,
) -> Result<(), NativeV2CliError> {
    let (workspace, source) = local_resolved_source(root, Path::new("git")).map_err(unusable)?;
    match source {
        Some(mut resolved) => {
            resolved.revision = start.clone();
            request.source = Some(NamedRunSource {
                resolved,
                dirty: false,
            });
        }
        None => request.memory_identity = Some(workspace),
    }
    Ok(())
}

/// One run that was admitted and has ended, as far as that could be confirmed.
pub(super) struct EndedRun {
    pub(super) checkout: Checkout,
    pub(super) run_id: RunId,
    pub(super) started_at: UnixTimestampMillis,
    pub(super) wall_time: Duration,
    pub(super) end: End,
}

pub(super) struct End {
    pub(super) outcome: Outcome,
    /// What the graph answered. Null when the run did not succeed.
    pub(super) output: Value,
    pub(super) token_usage: Option<TokenUsage>,
    /// `None` when it could not be read. The sample is stored all the same.
    pub(super) breakdown: Option<RunBreakdown>,
    /// Nothing can write to the checkout any more.
    pub(super) stopped: bool,
}

/// What every run of one command shares.
pub(super) struct Session<'a, B> {
    pub(super) backend: &'a B,
    pub(super) interrupt: Interrupt<'a>,
    pub(super) progress: Progress<'a>,
}

impl<'a, B: NativeV2CliBackend> Session<'a, B> {
    pub(super) fn new(backend: &'a B, interrupt: Interrupt<'a>, progress: Progress<'a>) -> Self {
        Self {
            backend,
            interrupt,
            progress,
        }
    }

    /// Runs the request once in the filled `checkout`. An error means that certainly no run was
    /// admitted, and then the checkout is gone. A run that may exist is followed like any other.
    pub(super) async fn perform(
        &mut self,
        request: &PreparedRunRequest,
        checkout: Checkout,
    ) -> Result<EndedRun, NativeV2CliError> {
        let backend = self.backend;
        let (run_id, started_at, clock) = match self.submit(request, &checkout).await {
            Ok(submitted) => submitted,
            Err(error) => {
                remove(&checkout);
                return Err(error);
            }
        };
        let ObservedEnd { end: observed, at } = {
            let signal = self.interrupt.wait();
            tokio::pin!(signal);
            wait_for_run_end(backend, &run_id, signal, &mut self.progress).await
        };
        let mut wall_time = at.duration_since(clock);
        if observed == RunEnd::Interrupted {
            eprintln!("zeroshot: interrupted; stopping run {}", run_id.as_str());
        }
        let status = settle(backend, &run_id, observed).await;
        if observed == RunEnd::Interrupted {
            wall_time = clock.elapsed();
        }
        Ok(EndedRun {
            end: End::read(backend, &run_id, status).await,
            checkout,
            run_id,
            started_at,
            wall_time,
        })
    }

    /// What a run really started with, and the models that answered in it. Facts that its controller
    /// did not leave stay unknown, and so do the models when the history could not be read.
    pub(super) async fn conditions(
        &self,
        planned: &Conditions,
        run_id: &RunId,
        breakdown: Option<&RunBreakdown>,
    ) -> Conditions {
        let observed = self.backend.local_run_conditions(run_id).await;
        planned
            .clone()
            .observed(observed.ok().flatten().unwrap_or_default())
            .resolved(breakdown)
    }

    /// An error means that certainly no run was admitted. When that is open after a failed
    /// submission, the run counts as admitted: it may be working in the checkout.
    async fn submit(
        &mut self,
        request: &PreparedRunRequest,
        checkout: &Checkout,
    ) -> Result<(RunId, UnixTimestampMillis, Instant), NativeV2CliError> {
        let backend = self.backend;
        let mut request = another_run(request)?;
        request.cwd = Some(checkout.path().to_path_buf());
        let run_id = request.run_id.clone();
        // An interrupt from here on stops an admitted run, so the submission itself must finish:
        // dropping it could leave a run behind that nobody knows.
        self.interrupt.or(std::future::ready(Ok(()))).await?;
        let started_at = crate::native_v2_runner::current_timestamp();
        let clock = Instant::now();
        let submitted = backend.run_submit(None, request).await;
        let id = run_id.as_str();
        match submitted {
            Ok(receipt) => {
                self.progress.submitted(&receipt);
                Ok((receipt.run_id, started_at, clock))
            }
            Err(error) if is_absent(backend, &run_id).await => Err(error),
            Err(error) => {
                eprintln!(
                    "zeroshot: {error}; run {id} may have started all the same, so this command \
                     waits for it; follow it with `zeroshot watch {id}`"
                );
                Ok((run_id, started_at, clock))
            }
        }
    }
}

pub(super) fn remove(checkout: &Checkout) {
    if let Err(error) = checkout.remove() {
        eprintln!(
            "zeroshot: could not remove the checkout {}: {error}; delete this folder yourself",
            checkout.path().display()
        );
    }
}

/// Whether it is certain that a failed submission left no run behind. A status that cannot be read
/// proves nothing, and neither does a missing run while a controller may still admit it.
async fn is_absent<B: NativeV2CliBackend>(backend: &B, run_id: &RunId) -> bool {
    if !is_unrecorded(backend, run_id).await {
        return false;
    }
    match backend.local_run_released(run_id).await {
        // The controller may have admitted the run before it exited.
        Ok(true) => is_unrecorded(backend, run_id).await,
        Ok(false) => false,
        // The storage of the run is already removed.
        Err(error) => is_not_found(&error),
    }
}

async fn is_unrecorded<B: NativeV2CliBackend>(backend: &B, run_id: &RunId) -> bool {
    let status = RunStatusParams::new(run_id.clone());
    matches!(backend.run_status(None, status).await, Err(error) if is_not_found(&error))
}

fn is_not_found(error: &NativeV2CliError) -> bool {
    matches!(
        error,
        NativeV2CliError::RunNotFound { .. }
            | NativeV2CliError::Ledger(RunLedgerError::RunNotFound)
    )
}

/// How a run ended: its last known status, and why this command had to stop it, if that is known.
struct Settled {
    status: Option<RunStatus>,
    cause: Option<&'static str>,
}

impl Settled {
    /// The cause explains only a failure that stopping the run itself has recorded. A run that
    /// ended before the stop took effect keeps its own result.
    fn reason<'a>(&self, recorded: &'a str) -> &'a str {
        match (self.cause, recorded) {
            (Some(cause), FORCE_STOPPED) => cause,
            // Stopping a run without a controller first records that the controller is gone.
            (Some(CONTROLLER_LOST), "runtime_lost") => CONTROLLER_LOST,
            _ => recorded,
        }
    }
}

/// Brings the run to a durable end. A run that is suspended, abandoned by its controller or
/// interrupted never gets there by itself.
async fn settle<B: NativeV2CliBackend>(backend: &B, run_id: &RunId, observed: RunEnd) -> Settled {
    let status = last_status(backend, run_id, observed).await;
    let cause = match &status {
        Some(RunStatus::Finished { .. }) => {
            return Settled {
                status,
                cause: None,
            };
        }
        Some(RunStatus::Suspended { .. }) => Some("suspended"),
        _ if observed == RunEnd::ControllerLost => Some(CONTROLLER_LOST),
        _ => None,
    };
    Settled {
        status: force_stop(backend, run_id).await.or(status),
        cause,
    }
}

/// Reads the status again when that fails, and when it does not show an end that was observed.
async fn last_status<B: NativeV2CliBackend>(
    backend: &B,
    run_id: &RunId,
    observed: RunEnd,
) -> Option<RunStatus> {
    let mut last = None;
    for attempt in 1..=STOP_ATTEMPTS {
        if attempt > 1 {
            tokio::time::sleep(STOP_RETRY_DELAY).await;
        }
        let params = RunStatusParams::new(run_id.clone());
        let Ok(result) = backend.run_status(None, params).await else {
            continue;
        };
        last = target_status(result.status);
        let ended = matches!(
            last,
            Some(RunStatus::Finished { .. } | RunStatus::Suspended { .. })
        );
        if ended || observed != RunEnd::Recorded {
            break;
        }
    }
    last
}

async fn force_stop<B: NativeV2CliBackend>(backend: &B, run_id: &RunId) -> Option<RunStatus> {
    let mut problem = String::new();
    for attempt in 1..=STOP_ATTEMPTS {
        if attempt > 1 {
            tokio::time::sleep(STOP_RETRY_DELAY).await;
        }
        let params = RunForceParams::new(run_id.clone());
        match backend.run_force(None, params).await {
            Ok(result) => {
                let status = target_status(result.status);
                if matches!(status, Some(RunStatus::Finished { .. })) {
                    return status;
                }
                problem = "it has not finished yet".to_owned();
            }
            Err(error) => problem = error.to_string(),
        }
    }
    eprintln!(
        "zeroshot: could not stop run {}: {problem}",
        run_id.as_str()
    );
    None
}

fn target_status(status: CliRunStatus) -> Option<RunStatus> {
    match status {
        CliRunStatus::Target(status) => Some(status),
        _ => None,
    }
}

impl End {
    async fn read<B: NativeV2CliBackend>(backend: &B, run_id: &RunId, settled: Settled) -> Self {
        let Some(RunStatus::Finished {
            terminal_result,
            metadata,
        }) = &settled.status
        else {
            let token_usage = match settled.status {
                Some(RunStatus::Suspended { metadata, .. }) => metadata.token_usage,
                _ => None,
            };
            return Self {
                output: Value::Null,
                outcome: Outcome::Failed {
                    reason: settled.cause.unwrap_or("stop_unconfirmed").to_owned(),
                },
                token_usage,
                breakdown: None,
                stopped: false,
            };
        };
        let (outcome, output) = match terminal_result {
            TerminalResult::Failed { reason, .. } => {
                let reason = settled.reason(reason.as_str()).to_owned();
                (Outcome::Failed { reason }, Value::Null)
            }
            TerminalResult::Succeeded { output } => (Outcome::Succeeded {}, output.clone()),
        };
        // The end is durable moments before the controller exits. The ledger is complete and the
        // files are final only then.
        let stopped = backend.local_run_released(run_id).await.unwrap_or(false);
        let breakdown = backend.local_run_breakdown(run_id).await.ok().flatten();
        Self {
            outcome,
            output,
            token_usage: total_usage(metadata.token_usage.clone(), breakdown.as_ref()),
            breakdown,
            stopped,
        }
    }
}

#[cfg(test)]
#[path = "local_run/tests.rs"]
mod tests;
