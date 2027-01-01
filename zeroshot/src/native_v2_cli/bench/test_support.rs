//! A backend that answers from a script, because a real controller gives most of these answers only by
//! chance.
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use openengine_cluster_protocol::{
    RunAttachParams, RunForceParams, RunId, HostedRunListPageParams, RunLogsParams,
    RunStatusParams, RunSubmitResult, RunWatchParams,
};
use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::{Value, json};

use super::sample::Outcome;
use crate::native_v2_cli::{
    CliRunForceResult, CliRunListResult, CliRunStatusResult, CliRunWatchEventNotification,
    CliSubscription, CliSubscriptionItem, NativeV2CliBackend, NativeV2CliError, PreparedRunRequest,
    TargetAdd,
};
use crate::native_v2_observability::history::breakdown::RunBreakdown;
use crate::native_v2_portable_controller::ControllerConditions;
use crate::v2_run_ledger::RunLedgerError;

#[path = "test_support/samples.rs"]
pub(in crate::native_v2_cli::bench) mod samples;

pub(in crate::native_v2_cli::bench) const RUN: &str = "0199f33f-3b44-7d21-9000-000000000001";

#[derive(Clone)]
pub(in crate::native_v2_cli::bench) enum Answer {
    Status(Value),
    NotFound,
    LedgerNotFound,
    Timeout,
}

impl Answer {
    pub(in crate::native_v2_cli::bench) fn succeeded() -> Self {
        Self::finished(json!({"status": "succeeded", "output": null}))
    }

    pub(in crate::native_v2_cli::bench) fn failed(reason: &str) -> Self {
        Self::finished(json!({"status": "failed", "reason": reason}))
    }

    fn finished(result: Value) -> Self {
        Self::Status(json!({"phase": "finished", "terminalResult": result, "metadata": {}}))
    }

    pub(in crate::native_v2_cli::bench) fn running() -> Self {
        Self::Status(json!({"phase": "running", "activeExecutions": []}))
    }

    pub(in crate::native_v2_cli::bench) fn suspended() -> Self {
        let status = crate::native_v2_cli::tests::support::future_wait_status();
        Self::Status(serde_json::to_value(status).assert_value())
    }

    /// The event with which a watch reports this status.
    pub(in crate::native_v2_cli::bench) fn event(self) -> CliRunWatchEventNotification {
        let Self::Status(status) = self else {
            panic!("only a status has an event");
        };
        serde_json::from_value(json!({
            "subscriptionId": "subscription", "runId": RUN, "title": "Benchmark fix",
            "size": "host", "cursor": "v2:3", "status": status,
        }))
        .assert_value()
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
pub(in crate::native_v2_cli::bench) enum Controller {
    Exited,
    Working,
    StorageRemoved,
}

pub(in crate::native_v2_cli::bench) struct ScriptedBackend {
    statuses: Answers,
    stops: Answers,
    controller: Controller,
    pub(in crate::native_v2_cli::bench) conditions: Option<ControllerConditions>,
    /// Without it nobody can watch the run.
    pub(in crate::native_v2_cli::bench) watch: Option<ScriptedWatch>,
}

impl ScriptedBackend {
    pub(in crate::native_v2_cli::bench) fn new(statuses: &[Answer], stops: &[Answer]) -> Self {
        Self {
            statuses: Answers::new(statuses),
            stops: Answers::new(stops),
            controller: Controller::Exited,
            conditions: None,
            watch: None,
        }
    }

    pub(in crate::native_v2_cli::bench) fn with_controller(
        mut self,
        controller: Controller,
    ) -> Self {
        self.controller = controller;
        self
    }
}

/// Delivers one event after a delay, and then stays silent.
#[derive(Clone)]
pub(in crate::native_v2_cli::bench) struct ScriptedWatch {
    pub(in crate::native_v2_cli::bench) delay: Duration,
    pub(in crate::native_v2_cli::bench) event: Option<Answer>,
}

#[async_trait]
impl CliSubscription<CliRunWatchEventNotification> for ScriptedWatch {
    async fn next(
        &mut self,
    ) -> Result<Option<CliSubscriptionItem<CliRunWatchEventNotification>>, NativeV2CliError> {
        tokio::time::sleep(self.delay).await;
        match self.event.take() {
            Some(answer) => Ok(Some(CliSubscriptionItem::Event(answer.event()))),
            None => std::future::pending().await,
        }
    }
}

/// A stdout whose reader has gone away.
#[derive(Default)]
pub(in crate::native_v2_cli::bench) struct Closed {
    pub(in crate::native_v2_cli::bench) attempts: usize,
}

impl std::io::Write for Closed {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        self.attempts += 1;
        Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "nobody reads",
        ))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(in crate::native_v2_cli::bench) struct NoEvents;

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
    type Watch = ScriptedWatch;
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
        _: HostedRunListPageParams,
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
    ) -> Result<ScriptedWatch, NativeV2CliError> {
        self.watch.clone().map_or_else(unavailable, Ok)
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

pub(in crate::native_v2_cli::bench) fn failed(reason: &str) -> Outcome {
    Outcome::Failed {
        reason: reason.to_owned(),
    }
}
