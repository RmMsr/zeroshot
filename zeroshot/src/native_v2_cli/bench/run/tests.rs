//! Whether a failed submission left a run behind, and what is stored then.
use std::process::Command;
use std::time::Duration;

use openengine_cluster_protocol::RunId;
use openengine_cluster_testkit::TemporaryDirectory;
use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};

use serde_json::json;

use super::super::test_support::{
    Answer, Closed, Controller, RUN, ScriptedBackend, ScriptedWatch, failed,
};
use super::*;
use crate::native_v2_candidate::test_support::{full_graph, success_node};
use crate::native_v2_cli::NeverDetach;
use crate::native_v2_portable_controller::ControllerConditions;

/// A session whose progress is of no interest.
fn session<'a>(
    backend: &'a ScriptedBackend,
    signal: &'a mut NeverDetach,
) -> Session<'a, ScriptedBackend> {
    let interrupt = Interrupt::new(signal, NO_SAMPLE);
    Session::new(backend, interrupt, Progress::text())
}

/// A benchmark of a real repository, up to the submission that the backend answers.
struct Prepared {
    _directory: TemporaryDirectory,
    benchmark: Benchmark,
}

fn git(directory: &Path, arguments: &[&str]) -> String {
    let mut command = Command::new("git");
    crate::native_v2_delivery::command::remove_repository_environment(&mut command);
    let output = command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(directory)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(arguments)
        .output()
        .assert_value();
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stdout)
        .assert_value()
        .trim_end()
        .to_owned()
}

impl Prepared {
    fn new() -> Self {
        let directory = TemporaryDirectory::for_test("bench-perform");
        let path = std::fs::canonicalize(directory.as_path()).assert_value();
        let root = path.join("repository");
        std::fs::create_dir(&root).assert_value();
        git(&root, &["init", "--quiet"]);
        git(
            &root,
            &["commit", "--quiet", "--allow-empty", "-m", "start"],
        );
        let start = SourceRevisionId::new(git(&root, &["rev-parse", "HEAD"])).assert_value();
        let intent = json!({
            "title": "Benchmark fix",
            "graph": full_graph(vec![success_node()]),
            "initialInput": null,
            "runtime": {"harness": "codex", "provider": "openai", "size": "host", "nodes": {}},
            "submissionKey": "benchmark-fix",
        });
        let intent = serde_json::from_value(intent).assert_value();
        let benchmark = Benchmark {
            planned: Conditions::planned(&intent, DeliveryLevel::Local).assert_value(),
            place: Place {
                directory: root.clone(),
                root,
                state_root: path.join("state"),
                checkouts: path.join("checkouts"),
            },
            scenario: SampledScenario {
                name: "fix".to_owned(),
                digest: serde_json::from_value(json!("a".repeat(64))).assert_value(),
                start_commit: start,
            },
            request: PreparedRunRequest {
                run_id: RunId::new(RUN),
                intent,
                memory_identity: None,
                environment_ref: None,
                requests: None,
                context_sources: Vec::new(),
                git_credentials: None,
                cwd: None,
                worktree: None,
                source_connection: None,
                connections: BTreeMap::new(),
                github_token: None,
                source: None,
                profile: None,
            },
            destination: None,
            grader: None,
        };
        Self {
            _directory: directory,
            benchmark,
        }
    }

    async fn perform(&self, backend: &ScriptedBackend) -> Result<EndedRun, NativeV2CliError> {
        let mut signal = NeverDetach;
        let mut session = session(backend, &mut signal);
        self.benchmark.perform(&Stage::Measured, &mut session).await
    }

    /// Of a run whose result is not measured here any further.
    fn sample(&self, run: &EndedRun) -> Sample {
        serde_json::from_value(json!({
            "schema": sample::SCHEMA, "id": "sample", "scenario": self.benchmark.scenario,
            "startedAt": run.started_at, "role": "baseline", "tags": {},
            "conditions": self.benchmark.planned, "fingerprint": "b".repeat(64),
            "host": Host::describe(&self.benchmark.place.state_root),
            "outcome": run.end.outcome, "wallTimeMs": 1, "tokenUsage": null, "retries": null,
            "runId": run.run_id, "branch": null, "headCommit": null,
            "delivery": {"remoteBranch": null, "pullRequest": null, "timeMs": 0},
        }))
        .assert_value()
    }

    fn folder(&self) -> std::path::PathBuf {
        self.benchmark
            .place
            .state_root
            .join("benchmarks/fix/sample")
    }

    fn stored(&self) -> Value {
        let record = std::fs::read(self.folder().join("sample.json")).assert_value();
        serde_json::from_slice(&record).assert_value()
    }

    fn checkouts(&self) -> usize {
        std::fs::read_dir(&self.benchmark.place.checkouts)
            .assert_value()
            .count()
    }
}

#[tokio::test]
async fn a_failed_submission_without_a_run_leaves_nothing() {
    for (missing, controller) in [
        (Answer::NotFound, Controller::StorageRemoved),
        (Answer::NotFound, Controller::Exited),
        (Answer::LedgerNotFound, Controller::Exited),
    ] {
        let prepared = Prepared::new();
        let backend = ScriptedBackend::new(&[missing], &[]).with_controller(controller);

        let error = prepared.perform(&backend).await.map(|run| run.run_id);

        let error = error.assert_error().to_string();
        assert!(error.contains("submission failed"), "{error}");
        assert_eq!(prepared.checkouts(), 0);
        tokio::time::resume();
    }
}

#[tokio::test]
async fn a_run_that_was_admitted_despite_the_error_is_measured() {
    for statuses in [
        vec![Answer::succeeded()],
        vec![Answer::Timeout, Answer::succeeded()],
        // Admitted while the benchmark waited for the controller.
        vec![Answer::NotFound, Answer::succeeded()],
    ] {
        let prepared = Prepared::new();
        let backend = ScriptedBackend::new(&statuses, &[]);

        let run = prepared.perform(&backend).await.assert_value();

        assert_eq!(run.end.outcome, Outcome::Succeeded {});
        assert!(run.end.stopped);
        // A breakdown that cannot be read costs the run nothing else.
        assert_eq!(run.end.breakdown, None);
        assert_eq!(prepared.checkouts(), 1);
        tokio::time::resume();
    }
}

#[tokio::test]
async fn a_run_that_may_exist_keeps_its_checkout_and_is_named() {
    for (status, controller) in [
        (Answer::Timeout, Controller::StorageRemoved),
        (Answer::NotFound, Controller::Working),
    ] {
        let prepared = Prepared::new();
        let backend = ScriptedBackend::new(std::slice::from_ref(&status), &[Answer::Timeout])
            .with_controller(controller);
        let started = tokio::time::Instant::now();

        let run = prepared.perform(&backend).await.assert_value();

        assert!(started.elapsed() >= Duration::from_secs(120));
        assert_eq!(run.end.outcome, failed("controller_lost"));
        let id = run.run_id.as_str().to_owned();
        let sample = prepared.sample(&run);
        let mut printed = Vec::new();
        let mut signal = NeverDetach;
        let interrupt = Interrupt::new(&mut signal, NO_SAMPLE);
        let mut session = Session::new(&backend, interrupt, Progress::stream(&mut printed));
        let measured = MeasuredRun {
            run,
            sample: sample.clone(),
        };
        let concluded = prepared.benchmark.conclude(measured, &mut session).await;
        let error = concluded.assert_error().to_string();
        assert!(error.contains(&format!("force-stop {id}")), "{error}");
        assert_eq!(prepared.checkouts(), 1);
        let (folder, record) = (prepared.folder(), prepared.stored());
        let stored: Sample = serde_json::from_value(record.clone()).assert_value();
        assert_eq!(stored, sample);
        assert!(!folder.join("result.patch").exists());
        drop(session);
        let printed: Value = serde_json::from_slice(&printed).assert_value();
        assert_eq!(printed, json!({"path": folder, "sample": record}));
        tokio::time::resume();
    }
}

#[tokio::test]
async fn conditions_that_the_controller_did_not_leave_are_unknown() {
    let prepared = Prepared::new();
    let run = RunId::new(RUN);
    let digest = serde_json::from_value(json!("c".repeat(64))).assert_value();
    let mut backend = ScriptedBackend::new(&[], &[]);
    backend.conditions = Some(ControllerConditions {
        lessons_digest: Some(digest),
        ..Default::default()
    });
    let planned = &prepared.benchmark.planned;
    let mut signal = NeverDetach;
    let session = session(&backend, &mut signal);
    assert_ne!(session.conditions(planned, &run, None).await, *planned);

    let missing = ScriptedBackend::new(&[], &[]);
    let unreadable = ScriptedBackend::new(&[], &[]).with_controller(Controller::StorageRemoved);
    for backend in [missing, unreadable] {
        let mut signal = NeverDetach;
        let session = self::session(&backend, &mut signal);
        assert_eq!(session.conditions(planned, &run, None).await, *planned);
    }
}

#[tokio::test]
async fn a_warm_up_that_may_still_run_keeps_its_checkout() {
    let prepared = Prepared::new();
    let backend = ScriptedBackend::new(&[Answer::Timeout], &[Answer::Timeout]);
    let mut signal = NeverDetach;
    let mut session = session(&backend, &mut signal);

    let warm_up = prepared.benchmark.warm_up(&mut session).await;

    warm_up.assert_value();
    assert_eq!(prepared.checkouts(), 1);
}

#[tokio::test]
async fn the_wait_for_the_last_event_is_not_measured() {
    let prepared = Prepared::new();
    let mut backend = ScriptedBackend::new(&[Answer::succeeded()], &[]);
    // The status shows the end after two seconds.
    backend.watch = Some(ScriptedWatch {
        delay: Duration::from_secs(3),
        event: Some(Answer::succeeded()),
    });
    let mut printed = Vec::new();
    let mut signal = NeverDetach;
    let interrupt = Interrupt::new(&mut signal, NO_SAMPLE);
    let mut session = Session::new(&backend, interrupt, Progress::stream(&mut printed));

    let run = prepared
        .benchmark
        .perform(&Stage::Measured, &mut session)
        .await;

    let wall_time = run.assert_value().wall_time;
    assert!(
        (Duration::from_secs(2)..Duration::from_secs(3)).contains(&wall_time),
        "{wall_time:?}"
    );
    drop(session);
    let last = printed.split(|byte| *byte == b'\n').rev().nth(1);
    let event: Value = serde_json::from_slice(last.assert_value()).assert_value();
    assert_eq!(event["status"]["phase"], "finished", "{event}");
}

#[tokio::test]
async fn a_closed_stdout_costs_the_exit_code_and_not_the_sample() {
    let prepared = Prepared::new();
    let mut backend = ScriptedBackend::new(&[Answer::succeeded()], &[]);
    backend.watch = Some(ScriptedWatch {
        delay: Duration::ZERO,
        event: Some(Answer::succeeded()),
    });
    let mut closed = Closed::default();
    let mut signal = NeverDetach;
    let interrupt = Interrupt::new(&mut signal, NO_SAMPLE);
    let mut session = Session::new(&backend, interrupt, Progress::stream(&mut closed));

    let run = prepared
        .benchmark
        .perform(&Stage::Measured, &mut session)
        .await;
    let run = run.assert_value();
    assert_eq!(run.end.outcome, Outcome::Succeeded {});
    // Git takes real time to collect the result.
    tokio::time::resume();
    let measured = MeasuredRun {
        sample: prepared.sample(&run),
        run,
    };
    let concluded = prepared.benchmark.conclude(measured, &mut session).await;
    concluded.assert_value_with("the sample is stored");

    let error = session.progress.finish(Ok(())).assert_error().to_string();
    assert!(error.contains("nobody reads"), "{error}");
    let stored = prepared.stored();
    assert_eq!(stored["outcome"]["status"], "succeeded", "{stored}");
    assert!(stored["branch"].is_string(), "{stored}");
    assert_eq!(prepared.checkouts(), 0);
    drop(session);
    assert_eq!(closed.attempts, 1);
}
