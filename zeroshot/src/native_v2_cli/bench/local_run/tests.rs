//! How a run ended, as far as the answers of its controller tell.
use super::super::test_support::{Answer, RUN, ScriptedBackend, ScriptedWatch, failed};
use super::*;
use crate::native_v2_cli::CliRunWatchEventNotification;
use crate::native_v2_cli::execution::RunObserver;

async fn end(backend: &ScriptedBackend, observed: RunEnd) -> End {
    let run = RunId::new(RUN);
    let settled = settle(backend, &run, observed).await;
    End::read(backend, &run, settled).await
}

#[tokio::test(start_paused = true)]
async fn a_recorded_end_is_read_again_and_never_stopped() {
    for unclear in [Answer::Timeout, Answer::running()] {
        for (recorded, outcome) in [
            (Answer::succeeded(), Outcome::Succeeded {}),
            (Answer::failed("worker_failed"), failed("worker_failed")),
        ] {
            let backend = ScriptedBackend::new(&[unclear.clone(), recorded], &[]);
            let end = end(&backend, RunEnd::Recorded).await;
            assert_eq!(end.outcome, outcome);
            assert!(end.stopped);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_result_that_only_the_stop_reveals_is_kept() {
    for observed in [
        RunEnd::Recorded,
        RunEnd::ControllerLost,
        RunEnd::Interrupted,
    ] {
        for (recorded, outcome) in [
            (Answer::succeeded(), Outcome::Succeeded {}),
            (Answer::failed("worker_failed"), failed("worker_failed")),
        ] {
            let backend = ScriptedBackend::new(&[Answer::Timeout], &[Answer::Timeout, recorded]);
            assert_eq!(end(&backend, observed).await.outcome, outcome);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_stopped_run_fails_with_the_cause_that_is_known() {
    let (running, suspended) = (Answer::running(), Answer::suspended());
    for (status, observed, recorded, reason) in [
        (
            &running,
            RunEnd::ControllerLost,
            "force_stopped",
            "controller_lost",
        ),
        (
            &running,
            RunEnd::ControllerLost,
            "runtime_lost",
            "controller_lost",
        ),
        (&suspended, RunEnd::Recorded, "force_stopped", "suspended"),
        (
            &running,
            RunEnd::Interrupted,
            "force_stopped",
            "force_stopped",
        ),
        (
            &running,
            RunEnd::Interrupted,
            "runtime_lost",
            "runtime_lost",
        ),
        (
            &Answer::Timeout,
            RunEnd::Recorded,
            "force_stopped",
            "force_stopped",
        ),
    ] {
        let backend = ScriptedBackend::new(
            std::slice::from_ref(status),
            &[Answer::running(), Answer::failed(recorded)],
        );
        let end = end(&backend, observed).await;
        assert_eq!(end.outcome, failed(reason), "{observed:?} {recorded}");
        assert!(end.stopped);
    }
}

#[tokio::test(start_paused = true)]
async fn a_run_that_cannot_be_stopped_is_not_called_stopped() {
    for (observed, reason) in [
        (RunEnd::Interrupted, "stop_unconfirmed"),
        (RunEnd::Recorded, "stop_unconfirmed"),
        (RunEnd::ControllerLost, "controller_lost"),
    ] {
        let started = tokio::time::Instant::now();
        let backend = ScriptedBackend::new(&[Answer::running()], &[Answer::Timeout]);
        let end = end(&backend, observed).await;
        assert_eq!(end.outcome, failed(reason), "{observed:?}");
        assert!(!end.stopped);
        assert!(started.elapsed() < STOP_RETRY_DELAY * 5);
    }
}

/// What an observer was told.
#[derive(Debug, Default, Eq, PartialEq)]
struct Told {
    events: usize,
    incomplete: usize,
}

impl RunObserver for Told {
    fn event(&mut self, _: &CliRunWatchEventNotification) {
        self.events += 1;
    }

    fn incomplete(&mut self, _: &RunId, _: Option<&NativeV2CliError>) {
        self.incomplete += 1;
    }
}

const SECOND: Duration = Duration::from_secs(1);

/// Follows a run whose status is `status` at every poll, one each two seconds. Its last event comes
/// after `delay`, and an interrupt after `interrupt`. Answers with the observed end, the seconds
/// until it was observed and until the waiting ended, and what the observer was told.
async fn waited(
    status: Answer,
    delay: Option<Duration>,
    interrupt: Duration,
) -> (RunEnd, (u64, u64), Told) {
    let mut backend = ScriptedBackend::new(&[status], &[]);
    backend.watch = delay.map(|delay| ScriptedWatch {
        delay,
        event: Some(Answer::succeeded()),
    });
    let mut told = Told::default();
    let started = Instant::now();
    let signal = tokio::time::sleep(interrupt);
    tokio::pin!(signal);
    let run = RunId::new(RUN);
    let observed = wait_for_run_end(&backend, &run, signal, &mut told).await;
    let seconds = (
        observed.at.duration_since(started).as_secs(),
        started.elapsed().as_secs(),
    );
    (observed.end, seconds, told)
}

const NEVER: Duration = Duration::from_secs(3600);

#[tokio::test(start_paused = true)]
async fn the_last_event_may_follow_the_status_that_shows_the_end() {
    let (end, seconds, told) = waited(Answer::succeeded(), Some(SECOND * 3), NEVER).await;
    assert_eq!((end, seconds), (RunEnd::Recorded, (2, 3)));
    assert_eq!((told.events, told.incomplete), (1, 0));
}

#[tokio::test(start_paused = true)]
async fn a_last_event_that_never_comes_is_not_awaited_for_long() {
    let (end, seconds, told) = waited(Answer::succeeded(), Some(NEVER), NEVER).await;
    assert_eq!((end, seconds), (RunEnd::Recorded, (2, 4)));
    assert_eq!((told.events, told.incomplete), (0, 1));
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_ends_the_wait_for_the_last_event() {
    let (end, seconds, told) = waited(Answer::succeeded(), Some(NEVER), SECOND * 3).await;
    assert_eq!((end, seconds), (RunEnd::Recorded, (2, 3)));
    assert_eq!((told.events, told.incomplete), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_lost_controller_sends_no_last_event_to_wait_for() {
    let (end, seconds, _) = waited(Answer::Timeout, Some(NEVER), NEVER).await;
    assert_eq!((end, seconds), (RunEnd::ControllerLost, (120, 120)));
}

#[tokio::test(start_paused = true)]
async fn a_run_that_cannot_be_followed_is_polled_and_its_events_are_incomplete() {
    let (end, seconds, told) = waited(Answer::succeeded(), None, NEVER).await;
    assert_eq!((end, seconds), (RunEnd::Recorded, (2, 2)));
    assert_eq!((told.events, told.incomplete), (0, 1));
}
