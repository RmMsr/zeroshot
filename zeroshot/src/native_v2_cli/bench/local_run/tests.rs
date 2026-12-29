//! How a run ended, as far as the answers of its controller tell.
use super::super::test_support::{Answer, RUN, ScriptedBackend, failed};
use super::*;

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
