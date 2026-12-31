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
    recorded(&verified_events(&fixture).await)
}

/// The models in the only measurement.
fn recorded(events: &[DurableNodeEvent]) -> Option<Vec<String>> {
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
        json!({"agentId": "agent-1", "data": {"responseModel": "other"}}),
        json!({"data": {"responseModel": "other", "parentToolCallId": "tool-1"}}),
    ];
    for initiator in ["sub-agent", "sidekick", "mcp-sampling", "a-later-one"] {
        calls.push(json!({"data": {"responseModel": "other", "initiator": initiator}}));
    }
    for work in ["subagent", "sampling", "background", "compaction"] {
        let kind = format!("conversation-{work}");
        calls.push(json!({"data": {"responseModel": "other", "interactionType": kind}}));
    }
    calls
}

#[tokio::test]
async fn only_the_calls_of_the_main_agent_count() {
    assert_eq!(answered_by_github(&other_work()).await, known(&[]));
    let mut calls = other_work();
    calls.extend([
        json!({"data": {"responseModel": "a"}}),
        json!({"data": {"responseModel": "b", "initiator": "user"}}),
        json!({"data": {"responseModel": "c", "initiator": "agent",
            "interactionType": "conversation-agent"}}),
    ]);
    assert_eq!(answered_by_github(&calls).await, known(&["a", "b", "c"]));
    calls.push(json!({"data": {"initiator": "agent"}}));
    assert_eq!(answered_by_github(&calls).await, None);
}

/// One own call of a session that asks for `auto`, and the models that are known from it.
fn reports_of_github() -> [(Value, Option<Vec<String>>); 5] {
    [
        // Copilot chose this one.
        (json!({"model": "gpt-5.6"}), known(&["gpt-5.6"])),
        (json!({"model": "auto"}), None),
        (json!({"model": "AUTO"}), None),
        // What the provider returned is more exact than the name that Copilot used for the call.
        (
            json!({"model": "gpt-5.6", "responseModel": "gpt-5.6-2026-11-02"}),
            known(&["gpt-5.6-2026-11-02"]),
        ),
        (
            json!({"model": "auto", "responseModel": "auto"}),
            known(&["auto"]),
        ),
    ]
}

#[tokio::test]
async fn githubs_models_are_known_unless_copilot_only_repeats_the_request() {
    for (data, expected) in reports_of_github() {
        let found = answered_by_github(&[json!({"data": data})]).await;
        assert_eq!(found, expected, "{data}");
    }
}

#[tokio::test]
async fn a_provider_registry_without_the_model_leaves_the_session_with_github() {
    let registry = TestDirectory::new("copilot-other-registry");
    let path = registry.write(
        "providers.json",
        &json!({"providers": [{"name": "gateway", "baseUrl": "https://registry.example/v1"}],
            "models": []})
        .to_string(),
    );
    let environment = BTreeMap::from([
        ("GH_TOKEN".to_owned(), "gho_fake-secret".to_owned()),
        (
            "COPILOT_PROVIDERS_CONFIG".to_owned(),
            path.display().to_string(),
        ),
    ]);
    for (data, expected) in reports_of_github() {
        let calls = reporting(json!([{"data": data}]));
        let fixture = Fixture::with_local_provider("success", calls, environment.clone()).await;
        let found = answered(fixture).await;
        assert_eq!(found, expected, "{data}");
    }
}

#[tokio::test]
async fn on_the_users_own_provider_only_the_model_of_the_response_counts() {
    // The session asks for `auto` and sends `gateway-model` to the provider.
    for (data, expected) in [
        (json!({"model": "auto"}), None),
        (json!({"model": "gateway-model"}), None),
        (json!({"model": "gpt-5.6"}), None),
        (
            json!({"model": "gateway-model", "responseModel": "auto"}),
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

#[tokio::test]
async fn output_that_is_cut_off_or_malformed_leaves_the_models_unknown() {
    let named = json!([{"data": {"responseModel": "gpt-5.6"}}]);
    for (last_bytes, complete_output) in [
        ("", true),
        ("Content-Length: 100\r\n\r\n{", false),
        ("Content-Length: 1\r\n\r\n{", false),
    ] {
        let mut values = reporting(named.clone());
        values.insert("LAST_BYTES".to_owned(), last_bytes.to_owned());
        let fixture = Fixture::with_values("success", values).await;
        let (events, outcome) = complete(fixture.start(1).await).await;
        assert!(outcome.is_err(), "{last_bytes:?}");
        let expected = known(&["gpt-5.6"]).filter(|_| complete_output);
        assert_eq!(recorded(&events), expected, "{last_bytes:?}");
    }
}
