//! What a Claude invocation states about its cost and its models and shows of its tool time.
use super::*;

fn result(cost: f64) -> Value {
    let mut event = success(Value::Null, "session");
    event["model_usage_since_last_result"] = json!({"claude-opus": {
        "inputTokens": 10, "outputTokens": 2, "cacheReadInputTokens": 0,
        "cacheCreationInputTokens": 0, "costUSD": cost,
    }});
    // Running totals of the session, with the processes before a resume.
    event["total_cost_usd"] = json!(9.5);
    event["modelUsage"] = json!({"claude-opus": {"costUSD": 9.5}});
    event
}

fn push(transcript: &mut ClaudeTranscript, event: Value) {
    let mut bytes = Vec::new();
    append_event(&mut bytes, event);
    transcript.push(&bytes);
}

fn tool_use(id: &str) -> Value {
    json!({"type": "assistant", "session_id": "session", "message": {"content": [
        {"type": "tool_use", "id": id, "name": "Bash", "input": {}}]}})
}

fn tool_result(id: &str) -> Value {
    json!({"type": "user", "session_id": "session", "message": {"content": [
        {"type": "tool_result", "tool_use_id": id, "content": "done"}]}})
}

#[test]
fn the_cost_covers_this_process_and_never_the_resumed_session() {
    let mut transcript = ClaudeTranscript::new(Vec::new());
    assert_eq!(transcript.cost_nano_usd(), None);
    push(&mut transcript, result(0.25));
    push(&mut transcript, result(0.5));
    assert_eq!(transcript.cost_nano_usd(), Some(750_000_000));

    let mut totals_only = result(0.25);
    let fields = totals_only.as_object_mut().assert_value();
    fields.remove("model_usage_since_last_result");
    push(&mut transcript, totals_only);
    assert_eq!(transcript.cost_nano_usd(), None);
}

#[tokio::test(start_paused = true)]
async fn tool_time_lasts_from_the_call_to_its_result() {
    let mut transcript = ClaudeTranscript::new(Vec::new());
    assert_eq!(transcript.tool_time(Instant::now()), Some(Duration::ZERO));
    push(&mut transcript, tool_use("a"));
    tokio::time::advance(Duration::from_millis(40)).await;
    push(&mut transcript, tool_result("a"));
    tokio::time::advance(Duration::from_millis(40)).await;
    let mut ended = result(0.25);
    // Claude Code's own durations span resumed processes and API calls that overlap.
    ended["duration_ms"] = json!(1);
    ended["duration_api_ms"] = json!(1);
    push(&mut transcript, ended);
    let time = transcript.tool_time(Instant::now());
    assert_eq!(time, Some(Duration::from_millis(40)));

    push(&mut transcript, tool_result("never-called"));
    assert_eq!(transcript.tool_time(Instant::now()), None);
}

fn answer(model: Value) -> Value {
    json!({"type": "assistant", "session_id": "session", "parent_tool_use_id": null,
        "message": {"model": model, "content": [{"type": "text", "text": "a"}]}})
}

fn stream_start(model: &str) -> Value {
    json!({"type": "stream_event", "session_id": "session", "parent_tool_use_id": null,
        "event": {"type": "message_start", "message": {"id": "m", "model": model}}})
}

fn answered(events: &[Value]) -> Option<Vec<String>> {
    let mut transcript = ClaudeTranscript::new(Vec::new());
    // The model that Claude Code is going to ask for, which is no response.
    push(
        &mut transcript,
        json!({"type": "system", "subtype": "init", "session_id": "session",
            "model": "claude-expected"}),
    );
    for event in events {
        push(&mut transcript, event.clone());
    }
    names(&transcript)
}

fn names(transcript: &ClaudeTranscript) -> Option<Vec<String>> {
    let models = transcript.models()?;
    let names = models.iter().map(|model| model.as_str().to_owned());
    Some(names.collect())
}

#[test]
fn a_lost_record_leaves_the_models_unknown() {
    let read = |lost: ProviderJsonLine| {
        let mut transcript = ClaudeTranscript::new(Vec::new());
        push(&mut transcript, answer(json!("claude-a")));
        transcript.accept_records([lost]);
        push(&mut transcript, answer(json!("claude-b")));
        names(&transcript)
    };
    let both = vec!["claude-a".to_owned(), "claude-b".to_owned()];
    let record = |text: &str| ProviderJsonLine::Record(text.as_bytes().to_vec());
    assert_eq!(read(record("")), Some(both));
    for malformed in ["{\"type\": \"assistant\",", "[]", "{}"] {
        assert_eq!(read(record(malformed)), None, "{malformed}");
    }
    assert_eq!(read(ProviderJsonLine::Oversized), None);
}

#[test]
fn the_models_are_those_of_the_responses_to_the_node_itself() {
    let own = |names: &[&str]| Some(names.iter().map(|name| (*name).to_owned()).collect());
    let mut helped = result(0.25);
    helped["model_usage_since_last_result"]["claude-haiku"] = json!({"costUSD": 0.1});
    let mut subagent = answer(json!("claude-haiku"));
    subagent["parent_tool_use_id"] = json!("toolu_1");
    let mut background = answer(json!("claude-haiku"));
    background["agent_id"] = json!("a456838012fb65c82");
    let synthetic = answer(json!("<synthetic>"));
    let others = [subagent, background, synthetic, helped];
    // The `init` record and `modelUsage` are no response.
    assert_eq!(answered(&others), own(&[]));

    let mut events = others.to_vec();
    events.extend([
        stream_start("claude-opus-5-6"),
        answer(json!("claude-opus-5-6")),
    ]);
    assert_eq!(answered(&events), own(&["claude-opus-5-6"]));
    // A fallback to another model after the first response.
    events.push(stream_start("claude-opus-5"));
    let both = own(&["claude-opus-5", "claude-opus-5-6"]);
    assert_eq!(answered(&events), both);
    // One response without a model.
    events.push(answer(Value::Null));
    assert_eq!(answered(&events), None);
}
