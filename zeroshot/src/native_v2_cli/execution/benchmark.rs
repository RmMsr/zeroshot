//! Follows a local benchmark run to its end and hands on its events.
use std::pin::Pin;
use std::time::Duration;

use openengine_cluster_protocol::{
    ControllerState, RunId, RunLogEventNotification, RunStatus, RunStatusParams,
};
use tokio::time::{Instant, sleep, timeout};

use super::{
    CliOutcome, CliRunStatus, CliRunWatchEventNotification, DurableFollow, DurableFollowKind,
    DurableOutput, NativeV2CliBackend, NativeV2CliError, follow_durable_with_detach,
};

const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// How long the last event of a run may take after its status has shown the end.
const LAST_EVENT_LIMIT: Duration = POLL_INTERVAL;
/// A dead controller cannot always be told from a silent one, for example when its process ID is
/// in use again. After this time without any answer, stopping the run settles the question.
const SILENCE_LIMIT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::native_v2_cli) enum RunEnd {
    /// The run finished or is suspended; its status says which.
    Recorded,
    /// The interrupt signal arrived first, and the run may still be active.
    Interrupted,
    /// The controller died or stays silent, so nothing will end the run by itself.
    ControllerLost,
}

/// How a run ended, and when that was observed.
#[derive(Clone, Copy, Debug)]
pub(in crate::native_v2_cli) struct ObservedEnd {
    pub(in crate::native_v2_cli) end: RunEnd,
    pub(in crate::native_v2_cli) at: Instant,
}

impl ObservedEnd {
    fn now(end: RunEnd) -> Self {
        Self {
            end,
            at: Instant::now(),
        }
    }
}

/// Learns what a followed run does. It cannot end the run or the waiting for it.
pub(in crate::native_v2_cli) trait RunObserver {
    /// Each event of the run once, in order.
    fn event(&mut self, event: &CliRunWatchEventNotification);
    /// No more events follow, although the last one did not report the end of the run.
    fn incomplete(&mut self, run_id: &RunId, problem: Option<&NativeV2CliError>);
}

struct Observed<'a, O>(&'a mut O);

impl<O: RunObserver> DurableOutput for Observed<'_, O> {
    fn watch_event(&mut self, event: CliRunWatchEventNotification) -> Result<(), NativeV2CliError> {
        self.0.event(&event);
        Ok(())
    }

    /// A watch has no log events.
    fn log_event(&mut self, _: RunLogEventNotification) -> Result<(), NativeV2CliError> {
        Ok(())
    }
}

/// How following the events ended.
enum Followed {
    Ended(ObservedEnd),
    /// The status showed the end of the run, but the event about it did not arrive.
    Unreported(ObservedEnd, Option<NativeV2CliError>),
    /// There are no more events, and the run may go on.
    Lost(Option<NativeV2CliError>),
}

pub(in crate::native_v2_cli) async fn wait_for_run_end<B, D, O>(
    backend: &B,
    run_id: &RunId,
    mut interrupt: Pin<&mut D>,
    observer: &mut O,
) -> ObservedEnd
where
    B: NativeV2CliBackend,
    D: Future<Output = ()> + ?Sized,
    O: RunObserver,
{
    let polled = poll_run_end(backend, run_id);
    tokio::pin!(polled);
    let follow = DurableFollow {
        part_id: None,
        backend,
        target: None,
        run_id: run_id.clone(),
        kind: DurableFollowKind::Watch,
        initial_cursor: None,
        through_cursor: None,
        execution: None,
    };
    // The follow reports the end at once, but for a local run it reconnects without a limit and
    // cannot tell a dead controller. Polling decides that, and every case where following fails.
    let followed = {
        let mut output = Observed(&mut *observer);
        let followed = follow_durable_with_detach(follow, interrupt.as_mut(), &mut output);
        tokio::pin!(followed);
        tokio::select! {
            biased;
            followed = followed.as_mut() => match followed {
                Ok(CliOutcome::Detached) => Followed::Ended(ObservedEnd::now(RunEnd::Interrupted)),
                Ok(CliOutcome::Finished | CliOutcome::Failed) => {
                    Followed::Ended(ObservedEnd::now(RunEnd::Recorded))
                }
                Ok(CliOutcome::Completed) => Followed::Lost(None),
                Err(error) => Followed::Lost(Some(error)),
            },
            end = polled.as_mut() => {
                let observed = ObservedEnd::now(end);
                if end == RunEnd::Recorded {
                    // An interrupt ends this too, and changes nothing about the recorded end.
                    match timeout(LAST_EVENT_LIMIT, followed).await {
                        Ok(Ok(CliOutcome::Completed)) | Err(_) => {
                            Followed::Unreported(observed, None)
                        }
                        Ok(Ok(_)) => Followed::Ended(observed),
                        Ok(Err(error)) => Followed::Unreported(observed, Some(error)),
                    }
                } else {
                    Followed::Ended(observed)
                }
            }
        }
    };
    let problem = match followed {
        Followed::Ended(observed) => return observed,
        Followed::Unreported(observed, problem) => {
            observer.incomplete(run_id, problem.as_ref());
            return observed;
        }
        Followed::Lost(problem) => problem,
    };
    observer.incomplete(run_id, problem.as_ref());
    let end = tokio::select! {
        biased;
        () = interrupt.as_mut() => RunEnd::Interrupted,
        end = polled => end,
    };
    ObservedEnd::now(end)
}

async fn poll_run_end<B: NativeV2CliBackend>(backend: &B, run_id: &RunId) -> RunEnd {
    let mut answered = Instant::now();
    loop {
        sleep(POLL_INTERVAL).await;
        let status = backend
            .run_status(None, RunStatusParams::new(run_id.clone()))
            .await;
        if let Ok(status) = status {
            if matches!(
                status.status,
                CliRunStatus::Target(RunStatus::Finished { .. } | RunStatus::Suspended { .. })
            ) {
                return RunEnd::Recorded;
            }
            match status.controller.map(|controller| controller.state) {
                Some(ControllerState::Lost) => return RunEnd::ControllerLost,
                Some(ControllerState::Unknown) => {}
                None => answered = Instant::now(),
            }
        }
        if answered.elapsed() >= SILENCE_LIMIT {
            return RunEnd::ControllerLost;
        }
    }
}
