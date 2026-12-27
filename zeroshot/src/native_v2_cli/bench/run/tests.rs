//! How a run ended, and whether a failed submission left one behind. The backend answers from a
//! script, because a real controller gives most of these answers only by chance.
use std::collections::VecDeque;
use std::process::Command;
use std::sync::Mutex;

use async_trait::async_trait;
use openengine_cluster_protocol::{
    RunAttachParams, RunListParams, RunLogsParams, RunSubmitResult, RunWatchParams,
};
use openengine_cluster_testkit::TemporaryDirectory;
use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
use serde_json::Value;

use super::*;
use crate::native_v2_portable_controller::ControllerConditions;
use crate::native_v2_candidate::test_support::{full_graph, success_node};
use crate::native_v2_cli::{
    CliRunForceResult, CliRunListResult, CliRunStatusResult, CliSubscription, CliSubscriptionItem,
    NeverDetach, TargetAdd,
};

const RUN: &str = "0199f33f-3b44-7d21-9000-000000000001";

#[derive(Clone)]
enum Answer {
    Status(Value),
    NotFound,
    LedgerNotFound,
    Timeout,
}

impl Answer {
    fn succeeded() -> Self {
        Self::finished(json!({"status": "succeeded", "output": null}))
    }

    fn failed(reason: &str) -> Self {
        Self::finished(json!({"status": "failed", "reason": reason}))
    }

    fn finished(result: Value) -> Self {
        Self::Status(json!({"phase": "finished", "terminalResult": result, "metadata": {}}))
    }

    fn running() -> Self {
        Self::Status(json!({"phase": "running", "activeExecutions": []}))
    }

    fn suspended() -> Self {
        let status = crate::native_v2_cli::tests::support::future_wait_status();
        Self::Status(serde_json::to_value(status).assert_value())
    }

    fn result(self) -> Result<CliRunStatusResult, NativeV2CliError> {
        match self {
            Self::Status(status) => Ok(serde_json::from_value(json!({
                "runId": RUN, "title": "Benchmark fix", "size": "host", "atCursor": "v2:3",
                "status": status,
            }))
            .assert_value()),
            Self::NotFound => Err(NativeV2CliError::RunNotFound {
                run_id: RUN.to_owned(),
            }),
            Self::LedgerNotFound => Err(RunLedgerError::RunNotFound.into()),
            Self::Timeout => Err(NativeV2CliError::LocalRequestTimeout(
                "status timed out".to_owned(),
            )),
        }
    }
}

/// Answers in order; the last one repeats. A call without any answer is unexpected.
struct Answers(Mutex<VecDeque<Answer>>);

impl Answers {
    fn new(answers: &[Answer]) -> Self {
        Self(Mutex::new(answers.iter().cloned().collect()))
    }

    fn next(&self) -> Result<CliRunStatusResult, NativeV2CliError> {
        let mut answers = self.0.lock().assert_value();
        let next = answers.pop_front().assert_value_with("unexpected call");
        if answers.is_empty() {
            answers.push_back(next.clone());
        }
        next.result()
    }
}

#[derive(Clone, Copy)]
enum Controller {
    Exited,
    Working,
    StorageRemoved,
}

struct ScriptedBackend {
    statuses: Answers,
    stops: Answers,
    controller: Controller,
    conditions: Option<ControllerConditions>,
}

impl ScriptedBackend {
    fn new(statuses: &[Answer], stops: &[Answer]) -> Self {
        Self {
            statuses: Answers::new(statuses),
            stops: Answers::new(stops),
            controller: Controller::Exited,
            conditions: None,
        }
    }

    fn with_controller(mut self, controller: Controller) -> Self {
        self.controller = controller;
        self
    }
}

struct NoEvents;

#[async_trait]
impl<E: Send + 'static> CliSubscription<E> for NoEvents {
    async fn next(&mut self) -> Result<Option<CliSubscriptionItem<E>>, NativeV2CliError> {
        Ok(None)
    }
}

fn unavailable<T>() -> Result<T, NativeV2CliError> {
    Err(NativeV2CliError::Local("not in this script".to_owned()))
}

#[async_trait]
impl NativeV2CliBackend for ScriptedBackend {
    type Watch = NoEvents;
    type Logs = NoEvents;
    type Attach = NoEvents;

    async fn target_add(&self, _: TargetAdd) -> Result<(), NativeV2CliError> {
        unavailable()
    }

    async fn target_login(&self, _: &str) -> Result<(), NativeV2CliError> {
        unavailable()
    }

    async fn local_run_breakdown(
        &self,
        _: &RunId,
    ) -> Result<Option<RunBreakdown>, NativeV2CliError> {
        unavailable()
    }

    /// Fails always. From here on nothing but the clock is awaited, so waiting takes no time.
    async fn run_submit(
        &self,
        _: Option<&str>,
        _: PreparedRunRequest,
    ) -> Result<RunSubmitResult, NativeV2CliError> {
        tokio::time::pause();
        Err(NativeV2CliError::Local("submission failed".to_owned()))
    }

    async fn run_list(
        &self,
        _: Option<&str>,
        _: RunListParams,
    ) -> Result<CliRunListResult, NativeV2CliError> {
        unavailable()
    }

    async fn run_status(
        &self,
        _: Option<&str>,
        _: RunStatusParams,
    ) -> Result<CliRunStatusResult, NativeV2CliError> {
        self.statuses.next()
    }

    async fn run_watch(
        &self,
        _: Option<&str>,
        _: RunWatchParams,
    ) -> Result<NoEvents, NativeV2CliError> {
        unavailable()
    }

    async fn run_logs(
        &self,
        _: Option<&str>,
        _: RunLogsParams,
    ) -> Result<NoEvents, NativeV2CliError> {
        unavailable()
    }

    async fn run_attach(
        &self,
        _: Option<&str>,
        _: RunAttachParams,
    ) -> Result<NoEvents, NativeV2CliError> {
        unavailable()
    }

    async fn run_force(
        &self,
        _: Option<&str>,
        _: RunForceParams,
    ) -> Result<CliRunForceResult, NativeV2CliError> {
        self.stops.next()
    }

    async fn local_run_conditions(
        &self,
        _: &RunId,
    ) -> Result<Option<ControllerConditions>, NativeV2CliError> {
        match self.controller {
            Controller::StorageRemoved => unavailable(),
            _ => Ok(self.conditions.clone()),
        }
    }

    async fn local_run_released(&self, _: &RunId) -> Result<bool, NativeV2CliError> {
        match self.controller {
            Controller::Exited => Ok(true),
            Controller::Working => Ok(false),
            Controller::StorageRemoved => Err(NativeV2CliError::RunNotFound {
                run_id: RUN.to_owned(),
            }),
        }
    }
}

async fn end(backend: &ScriptedBackend, observed: RunEnd) -> End {
    let run = RunId::new(RUN);
    let settled = settle(backend, &run, observed).await;
    End::read(backend, &run, settled).await
}

fn failed(reason: &str) -> Outcome {
    Outcome::Failed {
        reason: reason.to_owned(),
    }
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
            root,
            state_root: path.join("state"),
            checkouts: path.join("checkouts"),
            scenario: SampledScenario {
                name: "fix".to_owned(),
                digest: serde_json::from_value(json!("a".repeat(64))).assert_value(),
                start_commit: start,
            },
            request: PreparedRunRequest {
                run_id: RunId::new(RUN),
                intent,
                memory_identity: None,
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
        };
        Self {
            _directory: directory,
            benchmark,
        }
    }

    async fn perform(&self, backend: &ScriptedBackend) -> Result<EndedRun, NativeV2CliError> {
        let mut signal = NeverDetach;
        let mut interrupt = Interrupt::new(&mut signal);
        self.benchmark.perform(backend, &mut interrupt).await
    }

    fn checkouts(&self) -> usize {
        std::fs::read_dir(&self.benchmark.checkouts)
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
        let sample: Sample = serde_json::from_value(json!({
            "schema": sample::SCHEMA, "id": "sample", "scenario": prepared.benchmark.scenario,
            "startedAt": run.started_at, "role": "baseline", "tags": {},
            "conditions": prepared.benchmark.planned, "fingerprint": "b".repeat(64),
            "host": Host::describe(&prepared.benchmark.state_root),
            "outcome": run.end.outcome, "wallTimeMs": 1, "tokenUsage": null, "retries": null,
            "runId": id, "branch": null, "headCommit": null,
            "delivery": {"remoteBranch": null, "pullRequest": null, "timeMs": 0},
        }))
        .assert_value();
        let mut printed = Vec::new();
        let mut signal = NeverDetach;
        let mut interrupt = Interrupt::new(&mut signal);
        let measured = MeasuredRun {
            run,
            sample: sample.clone(),
        };
        let concluded = prepared
            .benchmark
            .conclude(measured, &mut interrupt, &mut printed);
        let error = concluded.await.assert_error().to_string();
        assert!(error.contains(&format!("force-stop {id}")), "{error}");
        assert_eq!(prepared.checkouts(), 1);
        let folder = prepared.benchmark.state_root.join("benchmarks/fix/sample");
        let stored = std::fs::read(folder.join("sample.json")).assert_value();
        let stored: Sample = serde_json::from_slice(&stored).assert_value();
        assert_eq!(stored, sample);
        assert!(!folder.join("result.patch").exists());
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
    let known = prepared.benchmark.conditions(&backend, &run).await;
    assert_ne!(known, prepared.benchmark.planned);

    let missing = ScriptedBackend::new(&[], &[]);
    let unreadable = ScriptedBackend::new(&[], &[]).with_controller(Controller::StorageRemoved);
    for backend in [missing, unreadable] {
        let unknown = prepared.benchmark.conditions(&backend, &run).await;
        assert_eq!(unknown, prepared.benchmark.planned);
    }
}

#[tokio::test]
async fn a_warm_up_that_may_still_run_keeps_its_checkout() {
    let prepared = Prepared::new();
    let backend = ScriptedBackend::new(&[Answer::Timeout], &[Answer::Timeout]);
    let mut signal = NeverDetach;
    let mut interrupt = Interrupt::new(&mut signal);

    let warm_up = prepared.benchmark.warm_up(&backend, &mut interrupt).await;

    warm_up.assert_value();
    assert_eq!(prepared.checkouts(), 1);
}
