//! What a Pi invocation states about its cost and its models and shows of its tool time.
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;

use super::super::{PiTranscript, ProviderTranscript};

fn push(transcript: &mut PiTranscript, event: &Value) {
    transcript.push(format!("{event}\n").as_bytes());
}

fn message_start() -> Value {
    json!({"type": "message_start", "message": {"role": "assistant", "content": []}})
}

fn message_end(cost: &Value) -> Value {
    json!({"type": "message_end", "message": {
        "role": "assistant", "content": [], "stopReason": "toolUse",
        "usage": {"input": 5, "output": 1, "cost": {"input": 7, "total": cost}},
    }})
}

fn tool(phase: &str, id: &str) -> Value {
    json!({"type": format!("tool_execution_{phase}"), "toolName": "bash", "toolCallId": id})
}

fn cost(events: &[Value]) -> Option<u64> {
    let mut transcript = PiTranscript::new(Vec::new());
    for event in events {
        push(&mut transcript, event);
    }
    transcript.cost_nano_usd()
}

#[test]
fn the_cost_sums_the_settled_total_of_each_message() {
    let (first, second) = (message_end(&json!(0.25)), message_end(&json!(0.5)));
    assert_eq!(cost(&[]), None);
    let settled = [
        message_start(),
        // A running value of the message is replaced by the settled one.
        json!({"type": "message_update", "usage": {"input": 5, "output": 0, "cost": {"total": 9}}}),
        first.clone(),
        message_start(),
        second,
    ];
    assert_eq!(cost(&settled), Some(750_000_000));
    // The next message has no settled cost yet, or never got one.
    let open = [message_start(), first.clone(), message_start()];
    assert_eq!(cost(&open), None);
    let skipped = [message_start(), message_start(), first];
    assert_eq!(cost(&skipped), None);
}

#[test]
fn a_message_without_a_price_leaves_the_cost_unknown() {
    let known = message_end(&json!(0.25));
    for unpriced in [json!(0), json!(null), json!(-1)] {
        let events = [known.clone(), message_end(&unpriced), known.clone()];
        assert_eq!(cost(&events), None, "{unpriced}");
    }
}

/// The cost, input tokens and output tokens after these events.
fn accounting(events: &[Value]) -> (Option<u64>, Option<(u64, u64)>) {
    let mut transcript = PiTranscript::new(Vec::new());
    for event in events {
        push(&mut transcript, event);
    }
    let usage = transcript.token_usage();
    let tokens = usage.map(|usage| (usage.input_tokens.get(), usage.output_tokens.get()));
    (transcript.cost_nano_usd(), tokens)
}

#[test]
fn a_started_compaction_needs_a_cost_and_usage_of_its_own() {
    let unknown = (None, None);
    let message = message_end(&json!(0.25));
    let start = json!({"type": "compaction_start", "reason": "threshold"});
    let compacted = json!({"type": "compaction_end", "result": {"summary": "short",
        "usage": {"input": 9, "output": 2, "cost": {"total": 0.5}}}});
    let events = [
        message.clone(),
        start.clone(),
        compacted.clone(),
        message.clone(),
    ];
    assert_eq!(accounting(&events[..3]), (Some(750_000_000), Some((14, 3))));
    assert_eq!(accounting(&events), (Some(1_000_000_000), Some((19, 4))));
    // Aborted, failed, or done by an extension that states no usage or an unreadable one.
    for result in [
        json!(null),
        json!({"summary": "short"}),
        json!({"summary": "short", "usage": {"input": -1, "output": 2}}),
    ] {
        let end = json!({"type": "compaction_end", "result": result});
        let events = [message.clone(), start.clone(), end, message.clone()];
        assert_eq!(accounting(&events), unknown, "{result}");
    }
    // The process ended first, or the end was lost.
    assert_eq!(accounting(&[message.clone(), start.clone()]), unknown);
    let lost = [message.clone(), start.clone(), start.clone(), compacted];
    assert_eq!(accounting(&lost), unknown);
    // Pi gave up on an overflow without another request.
    let refused = json!({"type": "compaction_end", "reason": "overflow", "aborted": false});
    let kept = (Some(250_000_000), Some((5, 1)));
    assert_eq!(accounting(&[message.clone(), refused]), kept);
    // A sum that cannot be represented.
    let largest = json!({"type": "compaction_end", "result": {"usage": {
        "input": openengine_cluster_protocol::MAX_SAFE_GENERATION, "output": 2}}});
    assert_eq!(accounting(&[message, start, largest]).1, None);
}

#[test]
fn a_compaction_keeps_the_running_usage_of_a_message() {
    let update = json!({"type": "message_update", "usage": {"input": 3, "output": 1}});
    let start = json!({"type": "compaction_start", "reason": "threshold"});
    let compacted = json!({"type": "compaction_end", "result": {
        "usage": {"input": 9, "output": 2, "cost": {"total": 0.5}}}});
    let events = [message_start(), update, start, compacted];
    assert_eq!(accounting(&events).1, Some((12, 3)));
}

#[tokio::test(start_paused = true)]
async fn tool_time_is_kept_when_a_message_starts_tool_ids_over() {
    let mut transcript = PiTranscript::new(Vec::new());
    for milliseconds in [30, 12] {
        push(&mut transcript, &message_start());
        push(&mut transcript, &message_end(&json!(0.25)));
        push(&mut transcript, &tool("start", "call_0"));
        tokio::time::advance(Duration::from_millis(milliseconds)).await;
        push(&mut transcript, &tool("end", "call_0"));
        tokio::time::advance(Duration::from_millis(100)).await;
    }
    push(&mut transcript, &message_start());
    let time = transcript.tool_time(Instant::now());
    assert_eq!(time, Some(Duration::from_millis(42)));
}

/// The settled message of a response, as one of Pi's APIs reports its model.
fn answered(api: &str, model: &str, response_model: Option<&str>) -> Value {
    let mut message = message_end(&json!(0.25));
    message["message"]["api"] = json!(api);
    message["message"]["model"] = json!(model);
    if let Some(response_model) = response_model {
        message["message"]["responseModel"] = json!(response_model);
    }
    message
}

fn models(requested: &str, events: &[Value]) -> Option<Vec<String>> {
    let mut transcript = PiTranscript::new(Vec::new()).requesting(requested);
    for event in events {
        push(&mut transcript, event);
    }
    let models = transcript.models()?;
    let names = models.iter().map(|model| model.as_str().to_owned());
    Some(names.collect())
}

#[test]
fn a_model_counts_only_where_the_response_was_asked_for_it() {
    let known = |name: &str| Some(vec![name.to_owned()]);
    let reads = ["anthropic-messages", "openai-completions"];
    let echoes = ["openai-responses", "azure-openai-responses", "a-later-api"];
    for api in reads {
        let other = answered(api, "opus", Some("opus-5-6"));
        assert_eq!(models("opus", &[other]), known("opus-5-6"), "{api}");
        // Without `responseModel` the response named the same model.
        let equal = answered(api, "opus-5-6", None);
        assert_eq!(models("opus-5-6", &[equal]), known("opus-5-6"), "{api}");
    }
    for api in echoes {
        let equal = answered(api, "gpt-5.6", None);
        for requested in ["gpt-5.6", "openai/gpt-5.6"] {
            let found = models(requested, std::slice::from_ref(&equal));
            assert_eq!(found, None, "{api} {requested}");
        }
        // Pi itself resolved the requested name.
        let resolved = models("gpt", &[equal]);
        assert_eq!(resolved, known("gpt-5.6"), "{api}");
    }
}

#[test]
fn the_models_of_a_turn_are_complete_or_unknown() {
    let first = answered("anthropic-messages", "opus", Some("opus-a"));
    let second = answered("anthropic-messages", "opus", Some("opus-b"));
    let both = Some(vec!["opus-a".to_owned(), "opus-b".to_owned()]);
    let mut failed = answered("anthropic-messages", "opus", None);
    failed["message"]["stopReason"] = json!("error");
    // A request that failed before a response names no model, and that is no gap.
    let events = [failed.clone(), second.clone(), first.clone()];
    assert_eq!(models("opus", &events), both);
    assert_eq!(models("opus", &[failed]), Some(Vec::new()));
    let unnamed = message_end(&json!(0.25));
    assert_eq!(models("opus", &[first, unnamed, second]), None);
}
