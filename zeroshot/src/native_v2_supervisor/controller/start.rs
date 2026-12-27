use super::*;
use crate::native_v2_contract::InvocationMeasurement;
use super::resolution::InitialEnvironment;
use tokio::time::Instant;

pub(super) struct PendingNode {
    pub(super) invocation: NodeInvocation,
    pub(super) dispatch: crate::native_v2_runner::NodeDispatchMetadata,
}

enum Startup {
    Started(NodeHandle),
    /// The execution ended before a handle existed.
    Settled(DispatchResult),
}

impl NativeV2Supervisor {
    pub(super) async fn run_pending_node(
        self,
        pending: PendingNode,
        timeout: Option<Duration>,
        cancel: oneshot::Receiver<ExecutionInterrupt>,
    ) -> FinishedDispatch {
        let started = Instant::now();
        let reference = pending.invocation.reference.clone();
        let deadline = timeout.map(|duration| started + duration);
        let result = self
            .prepare_and_run(pending, deadline, cancel)
            .await
            .unwrap_or_else(DispatchResult::StartFailure);
        FinishedDispatch {
            execution: reference.execution,
            reference,
            result,
            elapsed: started.elapsed(),
        }
    }

    async fn prepare_and_run(
        &self,
        pending: PendingNode,
        deadline: Option<Instant>,
        mut cancel: oneshot::Receiver<ExecutionInterrupt>,
    ) -> Result<DispatchResult, NativeV2SupervisorError> {
        let execution = pending.invocation.reference.execution;
        let is_agent = matches!(
            pending.invocation.binding,
            crate::native_v2_contract::NodeRuntimeBinding::Agent { .. }
        );
        match self.start_node(pending, deadline, &mut cancel).await? {
            Startup::Started(handle) => self.run_started_node(handle, deadline, cancel).await,
            Startup::Settled(result) => {
                // `NodeRunner::start` leaves no work behind without a handle, so no harness ran.
                // The ledger accepts this only before the execution is settled.
                if is_agent {
                    self.record_failure_logs(vec![RunEvent::InvocationMeasured {
                        execution,
                        measurement: Some(InvocationMeasurement::NOT_STARTED),
                    }])
                    .await;
                }
                Ok(result)
            }
        }
    }

    async fn start_node(
        &self,
        pending: PendingNode,
        deadline: Option<Instant>,
        cancel: &mut oneshot::Receiver<ExecutionInterrupt>,
    ) -> Result<Startup, NativeV2SupervisorError> {
        let PendingNode {
            invocation,
            dispatch,
        } = pending;
        let environment = match self
            .resolve_initial_environment(&invocation, deadline, cancel)
            .await?
        {
            InitialEnvironment::Ready(environment) => environment,
            InitialEnvironment::Stopped(result) => return Ok(Startup::Settled(result)),
        };
        if let Some(stopped) = self.startup_interrupt(deadline, cancel) {
            return Ok(Startup::Settled(stopped));
        }
        let delivery_state = if matches!(
            invocation.binding,
            crate::native_v2_contract::NodeRuntimeBinding::GitDelivery { .. }
        ) {
            let history = self.snapshot().await?.delivery_checkpoint()?;
            let retained = match &self.checkpoints {
                Some(store) => store.delivery_state().await?,
                None => None,
            };
            crate::native_v2_contract::DeliveryCheckpoint::latest(history, retained)
                .map_err(|_| NativeV2SupervisorError::InvalidState)?
        } else {
            None
        };
        let request = NodeRunRequest {
            delivery_state,
            dispatch,
            invocation,
            environment,
        };
        Ok(tokio::select! {
            biased;
            result = self.runner.start(request) => match result {
                Ok(handle) => Startup::Started(handle),
                Err(error) => Startup::Settled(DispatchResult::Completed(Err(error))),
            },
            stopped = self.wait_startup_interrupt(deadline, cancel) => Startup::Settled(stopped),
        })
    }

    async fn run_started_node(
        &self,
        mut handle: NodeHandle,
        deadline: Option<Instant>,
        mut cancel: oneshot::Receiver<ExecutionInterrupt>,
    ) -> Result<DispatchResult, NativeV2SupervisorError> {
        let reference = handle.reference().clone();
        let Some(output) = handle.take_initial_output() else {
            handle.cancel();
            let _ = handle.completion().await;
            return Err(NativeV2SupervisorError::InvalidState);
        };
        let registration = tokio::select! {
            biased;
            stopped = self.wait_startup_interrupt(deadline, &mut cancel) => Err(stopped),
            registered = self.register_live(&reference, &mut handle) => {
                registered.map_err(|_| DispatchResult::Completed(Ok(NodeCompletion {
                    reference: reference.clone(),
                    outcome: WorkerOutcome::declared_failure(WorkerErrorCode::Crash),
                })))
            }
        };
        let registration = match registration {
            Ok(registration) => registration,
            Err(stopped) => return Ok(self.drain_unregistered_node(handle, output, stopped).await),
        };
        let finished = run_dispatch(DispatchTask {
            handle,
            timeout: deadline.map(|deadline| deadline.saturating_duration_since(Instant::now())),
            cancel,
            ledger: self.ledger.clone(),
            run_id: self.run_id.clone(),
            registration,
            output,
        })
        .await;
        Ok(finished.result)
    }

    async fn drain_unregistered_node(
        &self,
        handle: NodeHandle,
        output: crate::native_v2_runner::DurableOutput,
        stopped: DispatchResult,
    ) -> DispatchResult {
        handle.cancel();
        let (sender, cancel) = oneshot::channel();
        drop(sender);
        let finished = run_dispatch(DispatchTask {
            handle,
            timeout: None,
            cancel,
            ledger: self.ledger.clone(),
            run_id: self.run_id.clone(),
            registration: None,
            output,
        })
        .await;
        if finished.result.cleanup_unconfirmed() {
            return finished.result;
        }
        match finished.result {
            DispatchResult::DurableEventFailure(error) => {
                DispatchResult::DurableEventFailure(error)
            }
            result => super::super::failure::preserve_interrupted_failure(Some(stopped), result),
        }
    }
}
