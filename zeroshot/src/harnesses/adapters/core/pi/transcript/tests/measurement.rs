//! What a Pi invocation states about its cost and shows of its tool time.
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
