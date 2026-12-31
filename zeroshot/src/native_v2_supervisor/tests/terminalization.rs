use super::*;

#[tokio::test]
async fn terminalizing_cancelled_writer_requires_confirmed_cleanup() {
    for reason in ["force_stopped", "runtime_lost"] {
        for cleanup_failed in [false, true] {
            let error = if cleanup_failed {
                NodeRunnerError::CleanupUnconfirmed
            } else {
                NodeRunnerError::Cancelled
            };
            let (harness, mut active) = start_cancellable_writer(error).await;
            let terminalize = async {
                if reason == "force_stopped" {
                    harness
                        .supervisor
                        .terminalize_force(&mut active.tasks)
                        .await
                } else {
                    harness.supervisor.terminalize_lost(&mut active.tasks).await
                }
            };
            let result = tokio::time::timeout(Duration::from_secs(1), terminalize)
                .await
                .assert_value_with("terminalization drains cancellation");
            let snapshot = stored_run(&harness.ledger).await.snapshot;
            if cleanup_failed {
                assert!(matches!(
                    result,
                    Err(NativeV2SupervisorError::CleanupUnconfirmed)
                ));
                assert!(snapshot.terminal.is_none());
                assert_eq!(snapshot.active_executions().count(), 1);
                let tail = harness
                    .ledger
                    .snapshot_and_tail(&harness.supervisor.run_id, None)
                    .await
                    .assert_value();
                assert!(tail.events.iter().any(|stored| matches!(&stored.event,
                    RunEvent::SafeLog { execution: Some(_), stream: SafeLogStream::Error, line, .. }
                        if line.as_str().contains("provider process cleanup could not be confirmed"))));
            } else {
                let expected = TerminalResult::Failed {
                    context: None,
                    reason: EnumLabel::new(reason).assert_value(),
                };
                assert_eq!(result.assert_value(), expected);
                assert_eq!(snapshot.terminal, Some(expected));
                assert!(snapshot.active_executions().next().is_none());
            }
            assert!(active.tasks.is_empty());
            assert_eq!(harness.driver.cancellations("worker"), 1);
            assert_eq!(harness.driver.starts("never"), 0);
            assert_eq!(harness.driver.state().active, 0);
        }
    }
}

/// What the ledger holds after a run whose active agent had already measured one invocation.
async fn accounting_after<F>(terminalize: F) -> (Vec<bool>, Vec<bool>)
where
    F: AsyncFnOnce(&NativeV2Supervisor, &mut ActiveDispatches),
{
    let (harness, mut active) = start_cancellable_writer(NodeRunnerError::Cancelled).await;
    let snapshot = stored_run(&harness.ledger).await.snapshot;
    let worker = snapshot.active_executions().next().assert_value();
    let execution = worker.reference.execution;
    let measured = RunEvent::InvocationMeasured {
        execution,
        measurement: Some(crate::native_v2_contract::InvocationMeasurement {
            duration_ms: 5,
            tool_ms: Some(1),
            cost_nano_usd: None,
            models: None,
        }),
    };
    let run_id = &harness.supervisor.run_id;
    harness
        .ledger
        .append(run_id, vec![measured])
        .await
        .assert_value();
    terminalize(&harness.supervisor, &mut active).await;
    let tail = harness.ledger.snapshot_and_tail(run_id, None).await;
    let tail = tail.assert_value();
    assert!(tail.snapshot.terminal.is_some());
    let (mut measurements, mut usages) = (Vec::new(), Vec::new());
    for stored in &tail.events {
        match &stored.event {
            RunEvent::InvocationMeasured { measurement, .. } => {
                measurements.push(measurement.is_some());
            }
            RunEvent::TokenUsageObserved { usage, .. } => usages.push(usage.is_some()),
            _ => {}
        }
    }
    (measurements, usages)
}

#[tokio::test]
async fn only_a_run_without_its_drivers_loses_accounting() {
    let nothing_lost = (vec![true], vec![]);
    let lost = (vec![true, false], vec![false]);
    let stopped = accounting_after(async |supervisor, active| {
        supervisor
            .terminalize_force(&mut active.tasks)
            .await
            .assert_value();
    });
    assert_eq!(stopped.await, nothing_lost, "force-stop");
    let refused = accounting_after(async |supervisor, active| {
        supervisor
            .terminalize_input_failure(&mut active.tasks, "node input is too large")
            .await
            .assert_value();
    });
    assert_eq!(refused.await, nothing_lost, "input failure");
    let recovered = accounting_after(async |supervisor, active| {
        active.tasks.shutdown().await;
        supervisor
            .terminalize_force(&mut JoinSet::new())
            .await
            .assert_value();
    });
    assert_eq!(
        recovered.await,
        lost,
        "force-stop of a previous controller's run"
    );
    let runtime_lost = accounting_after(async |supervisor, active| {
        supervisor
            .terminalize_lost(&mut active.tasks)
            .await
            .assert_value();
    });
    assert_eq!(runtime_lost.await, lost, "lost runtime");
    let failed = accounting_after(async |supervisor, active| {
        active.tasks.shutdown().await;
        supervisor
            .fail_runtime("supervisor failed", || {})
            .await
            .assert_value();
    });
    assert_eq!(failed.await, lost, "failed runtime");
}

async fn start_cancellable_writer(error: NodeRunnerError) -> (Harness, ActiveDispatches) {
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let harness = harness(
        graph(
            sequence(
                vec![
                    step("worker", 10_000),
                    step("never", 1_000),
                    succeed("done"),
                ],
                null_type(),
            ),
            null_type(),
        ),
        Value::Null,
        FakeDriver::scripted([(
            "worker",
            vec![Behavior::CancelAfterStart(barrier.clone(), error)],
        )]),
    )
    .await;
    let active = dispatch_initial(&harness).await;
    tokio::time::timeout(Duration::from_secs(1), barrier.wait())
        .await
        .assert_value_with("writer entered driver");
    (harness, active)
}

struct RejectedRuntimeCleanup;

#[async_trait]
impl RunRuntimeCleanup for RejectedRuntimeCleanup {
    async fn cleanup(&self, _exit: RunRuntimeExit) -> Result<(), RuntimeCleanupUnavailable> {
        Err(RuntimeCleanupUnavailable)
    }
}

#[tokio::test]
async fn runtime_failure_cause_stays_public_when_cleanup_is_unconfirmed() {
    let mut harness = harness(
        graph(
            sequence(vec![step("worker", 1_000), succeed("done")], null_type()),
            null_type(),
        ),
        Value::Null,
        FakeDriver::default(),
    )
    .await;
    harness.supervisor.runtime_cleanup = Some(Arc::new(RejectedRuntimeCleanup));
    let stopped = AtomicBool::new(false);
    let result = harness
        .supervisor
        .fail_runtime(
            "durable run state is inconsistent with the active supervisor",
            || {
                stopped.store(true, Ordering::SeqCst);
            },
        )
        .await;
    assert!(matches!(
        result,
        Err(NativeV2SupervisorError::RuntimeCleanup(_))
    ));
    assert!(!stopped.load(Ordering::SeqCst));
    assert!(
        stored_run(&harness.ledger)
            .await
            .snapshot
            .terminal
            .is_none()
    );
    let mut logs = super::failure_logs::public_subscription(&harness).await;
    let records = logs.read_available().await.assert_value();
    assert_eq!(
        records
            .iter()
            .map(|record| record.record.message.as_str())
            .collect::<Vec<_>>(),
        ["Runtime failed: durable run state is inconsistent with the active supervisor"]
    );
}

#[tokio::test]
async fn runtime_cleanup_failure_retains_actual_node_errors_without_settling_them() {
    for force in [false, true] {
        let (mut harness, mut active) =
            start_cancellable_writer(NodeRunnerError::SessionLost).await;
        harness.supervisor.runtime_cleanup = Some(Arc::new(RejectedRuntimeCleanup));
        let result = if force {
            harness
                .supervisor
                .terminalize_force(&mut active.tasks)
                .await
        } else {
            harness.supervisor.terminalize_lost(&mut active.tasks).await
        };
        assert!(matches!(
            result,
            Err(NativeV2SupervisorError::RuntimeCleanup(_))
        ));
        let snapshot = stored_run(&harness.ledger).await.snapshot;
        assert!(snapshot.terminal.is_none());
        assert_eq!(snapshot.active_executions().count(), 1);
        let mut logs = super::failure_logs::public_subscription(&harness).await;
        let records = logs.read_available().await.assert_value();
        assert!(records.iter().any(|record| {
            record
                .record
                .message
                .as_str()
                .contains("a reusable node session was lost")
        }));
    }
}
