//! Provider errors that arrive while the runtime is being cleaned up.
use super::*;

#[tokio::test]
async fn cancellation_during_cleanup_preserves_an_already_received_provider_error() {
    let fixture = Fixture::new("error_cleanup").await;
    let mut handle = fixture.start(1).await;
    let mut output = handle.take_initial_output().assert_value();
    tokio::time::timeout(Duration::from_secs(5), output.wait_until_saturated())
        .await
        .assert_value();
    handle.cancel();
    let (events, completion) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            async {
                let mut events = Vec::new();
                while let Ok(event) = output.recv().await {
                    events.push(event);
                }
                events
            },
            handle.completion()
        )
    })
    .await
    .assert_value();
    let error = completion.assert_error();
    assert!(
        matches!(&error, NodeRunnerError::DriverDetail(detail)
        if detail.contains("rejected [REDACTED]")),
        "{error:?}"
    );
    assert!(!format!("{events:?} {error}").contains("gho_fake-secret"));
    let (measurements, events): (Vec<_>, Vec<_>) = events
        .into_iter()
        .partition(|event| matches!(event, DurableNodeEvent::InvocationMeasured(Some(_))));
    assert_eq!(measurements.len(), 1);
    assert_eq!(
        events.len(),
        1027,
        "all trailing usage must survive cleanup"
    );
    assert!(
        error_output(&events).is_empty(),
        "terminal detail must not be duplicated"
    );
}

#[tokio::test]
async fn unconfirmed_cleanup_preserves_a_redacted_bounded_provider_diagnostic() {
    let secret = "gho_private-cleanup-cause";
    let detail = format!(
        "provider rejected {secret} \u{1b} {} final cause",
        "λ🦀".repeat(5000)
    );
    for error in [
        NodeRunnerError::DriverDetail(detail.clone()),
        NodeRunnerError::AuthenticationRequired(detail.clone()),
        NodeRunnerError::ModelUnavailable(detail),
    ] {
        let (_, control, mut output) = crate::native_v2_runner::test_support::control();
        let outcome = Err(error);
        assert_eq!(
            rpc_cleanup_failure(&outcome, &[secret.to_owned()], &control).await,
            NodeRunnerError::CleanupUnconfirmed
        );
        let DurableNodeEvent::Output {
            output: diagnostic, ..
        } = tokio::time::timeout(Duration::from_secs(5), output.recv())
            .await
            .assert_value()
            .assert_value()
        else {
            panic!("expected provider diagnostic before cleanup settlement");
        };
        assert_eq!(diagnostic.diagnostic, Some(FailureDiagnosticKind::Failure));
        assert_eq!(diagnostic.stream, LiveOutputStream::Error);
        assert!(diagnostic.text.contains("provider rejected [REDACTED]"));
        assert!(diagnostic.text.contains("final cause"));
        assert!(diagnostic.text.len() <= 8192);
        assert!(!diagnostic.text.contains(secret));
        assert!(!diagnostic.text.contains('\u{1b}'));
    }
}
