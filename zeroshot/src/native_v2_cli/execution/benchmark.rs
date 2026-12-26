//! Follows a local benchmark run to its end without printing its events.
use std::pin::Pin;
use std::time::Duration;

use openengine_cluster_protocol::{ControllerState, RunId, RunStatus, RunStatusParams};
use tokio::time::{Instant, sleep};

use super::{
    CliOutcome, CliRunStatus, DurableFollow, DurableFollowKind, NativeV2CliBackend,
    follow_durable_with_detach,
};

const POLL_INTERVAL: Duration = Duration::from_secs(2);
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

pub(in crate::native_v2_cli) async fn wait_for_run_end<B, D>(
    backend: &B,
    run_id: &RunId,
    mut interrupt: Pin<&mut D>,
) -> RunEnd
where
    B: NativeV2CliBackend,
    D: Future<Output = ()> + ?Sized,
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
        execution: None,
    };
    let mut sink = std::io::sink();
    // The follow reports the end at once, but for a local run it reconnects without a limit and
    // cannot tell a dead controller. Polling decides that, and every case where following fails.
    tokio::select! {
        biased;
        followed = follow_durable_with_detach(follow, interrupt.as_mut(), &mut sink) => {
            match followed {
                Ok(CliOutcome::Detached) => return RunEnd::Interrupted,
                Ok(CliOutcome::Finished | CliOutcome::Failed) => return RunEnd::Recorded,
                Ok(CliOutcome::Completed) | Err(_) => {}
            }
        }
        end = polled.as_mut() => return end,
    }
    tokio::select! {
        biased;
        () = interrupt.as_mut() => RunEnd::Interrupted,
        end = polled => end,
    }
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
