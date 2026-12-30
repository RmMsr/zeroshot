//! The models that Copilot reports for the calls of the node's own agent.
use super::*;

/// Lets the fake Copilot report these model calls.
fn reporting(calls: Value) -> BTreeMap<String, String> {
    BTreeMap::from([("USAGE_EVENTS".to_owned(), calls.to_string())])
}

/// The models of one invocation with GitHub's own models.
async fn answered_by_github(calls: &[Value]) -> Option<Vec<String>> {
    answered(Fixture::with_values("success", reporting(json!(calls))).await).await
}

async fn answered(fixture: Fixture) -> Option<Vec<String>> {
    let events = verified_events(&fixture).await;
    let mut measurements = events.iter().filter_map(|event| match event {
        DurableNodeEvent::InvocationMeasured(measurement) => Some(measurement),
        _ => None,
    });
    let measurement = measurements.next().assert_value().as_ref();
    assert!(measurements.next().is_none());
    let models = measurement.assert_value().models.as_ref()?;
    let names = models.iter().map(|model| model.as_str().to_owned());
    Some(names.collect())
}

fn known(names: &[&str]) -> Option<Vec<String>> {
    Some(names.iter().map(|name| (*name).to_owned()).collect())
}

/// Calls that are not the node's own, each with a model that must not be listed.
fn other_work() -> Vec<Value> {
    let mut calls = vec![
        json!({"agentId": "agent-1", "data": {"model": "other"}}),
        json!({"data": {"model": "other", "parentToolCallId": "tool-1"}}),
        json!({"data": {"model": "other", "initiator": "sub-agent"}}),
    ];
    for kind in ["conversation-subagent", "conversation-compaction"] {
        calls.push(json!({"data": {"model": "other", "interactionType": kind}}));
    }
    calls
}

#[tokio::test]
async fn only_the_calls_of_the_main_agent_count() {
    assert_eq!(answered_by_github(&other_work()).await, known(&[]));
    let mut calls = other_work();
    calls.push(json!({"data": {"model": "claude-opus-5.6"}}));
    // What the provider returned is more exact than the name that Copilot used for the call.
    calls.push(json!({"data": {"model": "gpt-5.6", "responseModel": "gpt-5.6-2026-11-02"}}));
    assert_eq!(
        answered_by_github(&calls).await,
        known(&["claude-opus-5.6", "gpt-5.6-2026-11-02"])
    );
    calls.push(json!({"data": {}}));
    assert_eq!(answered_by_github(&calls).await, None);
}

#[tokio::test]
async fn a_repeated_name_on_the_users_own_provider_is_no_report() {
    // The session asks its provider for `auto`.
    for (data, expected) in [
        (json!({"model": "auto"}), None),
        (json!({"model": "gpt-5.6"}), known(&["gpt-5.6"])),
        (
            json!({"model": "auto", "responseModel": "auto"}),
            known(&["auto"]),
        ),
    ] {
        let calls = reporting(json!([{"data": data}]));
        let environment = custom_provider_environment();
        let fixture = Fixture::with_local_provider("provider", calls, environment).await;
        let found = answered(fixture).await;
        assert_eq!(found, expected, "{data}");
    }
}
