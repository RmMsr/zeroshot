//! What an agent lane records when its adapter ends without a harness invocation.
use openengine_cluster_protocol::WorkerErrorCode;

use super::*;
use crate::native_v2_runner::DurableNodeEvent;
use crate::native_v2_runner::test_support::{admitted, request};

#[derive(Clone, Copy, Debug)]
enum Turn {
    Succeeds,
    Fails,
    ReportsError,
    FailsAfterLaunch,
    FailsToLaunch,
}

struct Adapter(Turn);

#[async_trait]
impl SessionFactory for Adapter {
    async fn open(
        &self,
        _invocation: &NodeInvocation,
        _environment: &ResolvedEnvironment,
    ) -> Result<Arc<dyn NodeSession>, NodeRunnerError> {
        Ok(Arc::new(AgentSession(AtomicBool::new(true))))
    }
}

#[async_trait]
impl NodeDriver for Adapter {
    async fn run(
        &self,
        _invocation: DriverInvocation,
        control: DriverControl,
    ) -> Result<WorkerOutcome, NodeRunnerError> {
        match self.0 {
            Turn::Succeeds => {
                return Ok(WorkerOutcome::Verified {
                    output: Value::Null,
                    artifacts: Vec::new(),
                });
            }
            Turn::ReportsError => {
                return Ok(WorkerOutcome::declared_failure(WorkerErrorCode::Crash));
            }
            Turn::Fails => {}
            // As `open_provider_process` does before a launch and after a failed one.
            Turn::FailsAfterLaunch => control.mark_launch_attempted(),
            Turn::FailsToLaunch => {
                control.mark_launch_attempted();
                let not_started = InvocationMeasurement::NOT_STARTED;
                control.record_invocation(Some(not_started)).await;
            }
        }
        Err(NodeRunnerError::Driver)
    }
}

async fn measurements(turn: Turn) -> Vec<Option<InvocationMeasurement>> {
    let lane = Arc::new(CandidateNodeLane {
        issues: None,
        scripts: None,
        decisions: None,
        comment_delivery: None,
        default_lane: codex_openai(),
        agents: BTreeMap::from([(
            codex_openai(),
            CandidateAgents::new(Arc::new(Adapter(turn))),
        )]),
        delivery: None,
    });
    let runner = NativeNodeRunner::new(&admitted(), lane.clone(), lane).assert_value();
    let started = runner.start(request("run", "worker", (1, 1))).await;
    let mut handle = started.assert_value();
    let mut durable = handle.take_initial_output().assert_value();
    let _ = handle.completion().await;
    let mut measurements = Vec::new();
    while let Ok(event) = durable.recv().await {
        if let DurableNodeEvent::InvocationMeasured(measurement) = event {
            measurements.push(measurement);
        }
    }
    measurements
}

#[tokio::test]
async fn only_an_agent_that_failed_before_any_launch_records_that_no_harness_ran() {
    let not_started = vec![Some(InvocationMeasurement::NOT_STARTED)];
    for (turn, expected) in [
        (Turn::Succeeds, vec![]),
        (Turn::Fails, not_started.clone()),
        (Turn::ReportsError, not_started.clone()),
        (Turn::FailsAfterLaunch, vec![]),
        (Turn::FailsToLaunch, not_started),
    ] {
        assert_eq!(measurements(turn).await, expected, "{turn:?}");
    }
}
