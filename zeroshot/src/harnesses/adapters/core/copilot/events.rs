use crate::harnesses::adapters::core::tool_activity::{ToolIdentity, ToolEntry, error_status};
use crate::native_v2_capsule::provider_process::text::ProviderText;
use serde_json::{Value, json};
use openengine_cluster_protocol::TokenCount;
use crate::native_v2_contract::TokenUsageDelta;
use crate::native_v2_capsule::provider_process::safe_provider_text;
use crate::native_v2_runner::{LiveOutput, LiveOutputStream, NodeRunnerError};
use super::rpc::{CopilotRpc, failure};

pub(super) async fn receive(
    rpc: &mut CopilotRpc<'_>,
    params: &Value,
) -> Result<(), NodeRunnerError> {
    let event = &params["event"];
    let kind = event["type"].as_str().unwrap_or("");
    if !known_event(kind) {
        return Ok(());
    }
    require_session(rpc, params)?;
    let data = &event["data"];
    match kind {
        "assistant.usage" => usage(rpc, event).await,
        "assistant.message_delta" | "assistant.reasoning_delta" | "assistant.tool_call_delta" => {
            let field = if kind == "assistant.tool_call_delta" {
                "inputDelta"
            } else {
                "deltaContent"
            };
            if data[field].as_str().is_some_and(|delta| !delta.is_empty()) {
                rpc.control.provider_progress();
            }
            Ok(())
        }
        "model.call_failure" => {
            if event["agentId"].is_null()
                && data["retryAttempt"].as_u64().is_some_and(|index| index > 0)
            {
                rpc.control.provider_retrying();
            }
            Ok(())
        }
        "assistant.message" => assistant_message(rpc, event).await,
        "user.message" => {
            if rpc.sending.is_some() && event["agentId"].is_null() && !rpc.prompt_accepted {
                rpc.prompt_accepted = true;
                rpc.message_id = data["messageId"].as_str().map(str::to_owned);
            }
            if let Some(content) = data["content"].as_str() {
                rpc.user_message_shown(content).await;
            }
            Ok(())
        }
        "session.error"
            if !event["agentId"].is_null()
                || matches!((rpc.message_id.as_deref(), data["originatingMessageId"].as_str()),
                (Some(sent), Some(failed)) if sent != failed) =>
        {
            Ok(())
        }
        "session.error" => session_error(data),
        "tool.execution_start" => tool_started(rpc, data).await,
        "permission.requested" => permission(rpc, data),
        "tool.execution_complete" => tool_completed(rpc, data).await,
        _ => Ok(()),
    }
}

fn session_error(data: &Value) -> Result<(), NodeRunnerError> {
    let message = data["message"]
        .as_str()
        .ok_or_else(|| failure("Copilot session error is invalid"))?;
    Err(super::recovery::classify(data, message).unwrap_or_else(|| failure(message)))
}

async fn tool_started(rpc: &mut CopilotRpc<'_>, data: &Value) -> Result<(), NodeRunnerError> {
    let name = data["toolName"]
        .as_str()
        .ok_or_else(|| failure("Copilot tool name is invalid"))?;
    let mut name = name.to_owned();
    if let Some(server) = data["mcpServerName"].as_str() {
        name = format!(
            "{server}.{} ({name})",
            data["mcpToolName"].as_str().unwrap_or("unknown")
        );
    }
    let identity = ToolIdentity {
        name,
        id: data["toolCallId"].as_str().map(str::to_owned),
    };
    if let Some(identity) = rpc.tools.observe(identity, false, Some(rpc.control)) {
        emit_tool(
            rpc,
            ToolEntry::call("Copilot", identity, data["arguments"].clone()),
            LiveOutputStream::System,
        )
        .await?;
    }
    Ok(())
}

async fn tool_completed(rpc: &mut CopilotRpc<'_>, data: &Value) -> Result<(), NodeRunnerError> {
    let identity = ToolIdentity {
        name: data["toolName"].as_str().unwrap_or("unknown").into(),
        id: data["toolCallId"].as_str().map(str::to_owned),
    };
    if let Some(identity) = rpc.tools.observe(identity, true, Some(rpc.control)) {
        let status = error_status(data["success"].as_bool().map(|success| !success));
        emit_tool(
            rpc,
            ToolEntry::completed(
                "Copilot",
                identity,
                status,
                json!({"result":data["result"],"error":data["error"]}),
            ),
            if data["success"].as_bool() == Some(false) {
                LiveOutputStream::Error
            } else {
                LiveOutputStream::System
            },
        )
        .await?;
    }
    Ok(())
}

async fn emit_tool(
    rpc: &CopilotRpc<'_>,
    entry: ToolEntry,
    stream: LiveOutputStream,
) -> Result<(), NodeRunnerError> {
    let text = entry.render(&ProviderText::new(&rpc.redactions));
    rpc.control.emit(LiveOutput::new(stream, text)?).await
}

fn known_event(kind: &str) -> bool {
    matches!(
        kind,
        "assistant.message"
            | "assistant.message_delta"
            | "assistant.reasoning_delta"
            | "assistant.tool_call_delta"
            | "user.message"
            | "assistant.usage"
            | "model.call_failure"
            | "session.error"
            | "permission.requested"
            | "tool.execution_start"
            | "tool.execution_complete"
    )
}

async fn assistant_message(rpc: &mut CopilotRpc<'_>, event: &Value) -> Result<(), NodeRunnerError> {
    if from_subagent(event) {
        return Ok(());
    }
    let content = event["data"]["content"]
        .as_str()
        .ok_or_else(|| failure("Copilot assistant content is invalid"))?;
    emit(rpc, LiveOutputStream::Output, content).await?;
    rpc.prompt_accepted = true;
    rpc.response = Some(content.to_owned());
    Ok(())
}

/// Events that arrive while the process ends still count towards usage and tool time.
pub(super) async fn receive_final(
    rpc: &mut CopilotRpc<'_>,
    params: &Value,
) -> Result<(), NodeRunnerError> {
    let kind = params["event"]["type"].as_str().unwrap_or("");
    if !matches!(
        kind,
        "assistant.usage" | "tool.execution_start" | "tool.execution_complete"
    ) {
        return Ok(());
    }
    require_session(rpc, params)?;
    let data = &params["event"]["data"];
    if kind == "assistant.usage" {
        return usage(rpc, &params["event"]).await;
    }
    let identity = ToolIdentity {
        name: "unknown".into(),
        id: data["toolCallId"].as_str().map(str::to_owned),
    };
    rpc.tools
        .record(identity, kind == "tool.execution_complete");
    Ok(())
}

fn require_session(rpc: &CopilotRpc<'_>, params: &Value) -> Result<(), NodeRunnerError> {
    if params["sessionId"].as_str() != Some(rpc.session_id.as_str()) {
        return Err(failure("Copilot event session identity is unexpected"));
    }
    Ok(())
}

async fn usage(rpc: &mut CopilotRpc<'_>, event: &Value) -> Result<(), NodeRunnerError> {
    if is_own_call(event) {
        let model = response_model(&event["data"], rpc.github_request());
        rpc.models.add(model);
    }
    rpc.control
        .record_token_usage(Some(parse_usage(&event["data"])?))
        .await
}

/// Whether a subagent sent the event, and not the main agent.
/// https://github.com/github/copilot-sdk/blob/540dc4e1ccd4aa174e7602465099a2aa93fab176/nodejs/src/generated/session-events.ts
/// (AssistantMessageEvent and AssistantMessageData, AssistantUsageEvent and AssistantUsageData)
///
/// `agentId` is absent for events from the main agent. `parentToolCallId` is its deprecated
/// predecessor.
fn from_subagent(event: &Value) -> bool {
    !event["agentId"].is_null() || !event["data"]["parentToolCallId"].is_null()
}

/// Whether the main agent made the model call, and neither a subagent nor Copilot for itself.
/// https://github.com/github/copilot-sdk/blob/540dc4e1ccd4aa174e7602465099a2aa93fab176/nodejs/src/generated/session-events.ts
/// (AssistantUsageEvent and AssistantUsageData)
///
/// That reference says that `initiator` is absent for calls that the user started. The CLI (1.0.60 and
/// 1.0.70) fills it for the main agent too, with `user` or `agent` from its `X-Initiator` header.
/// Other work has values such as `sub-agent`, `sidekick` and `mcp-sampling`.
fn is_own_call(event: &Value) -> bool {
    const OTHER_WORK: [&str; 4] = ["subagent", "sampling", "background", "compaction"];
    let data = &event["data"];
    let main_agent = match &data["initiator"] {
        Value::Null => true,
        initiator => matches!(initiator.as_str(), Some("user" | "agent")),
    };
    let other_work = data["interactionType"]
        .as_str()
        .is_some_and(|kind| OTHER_WORK.iter().any(|work| kind.ends_with(work)));
    !from_subagent(event) && main_agent && !other_work
}

/// The same reference: `responseModel` is what the provider returned, and `model` the identifier that
/// Copilot used for the call. The CLI fills `model` from its own configuration and not from the
/// response (1.0.60 and 1.0.70, which have no `responseModel` yet). With GitHub's models it tells
/// something only when Copilot chose another model than the requested one, as for `auto`. With the
/// user's own provider it can be any of the configured names, so there it never counts.
fn response_model<'a>(data: &'a Value, github_request: Option<&str>) -> Option<&'a str> {
    data["responseModel"].as_str().or_else(|| {
        let requested = github_request?;
        data["model"]
            .as_str()
            .filter(|model| !model.eq_ignore_ascii_case(requested))
    })
}

fn parse_usage(data: &Value) -> Result<TokenUsageDelta, NodeRunnerError> {
    let mut usage = TokenUsageDelta {
        input_tokens: count(data, "inputTokens")?,
        output_tokens: count(data, "outputTokens")?,
        cache_read_input_tokens: optional_count(data, "cacheReadTokens")?,
        cache_creation_input_tokens: optional_count(data, "cacheWriteTokens")?,
    };
    // Copilot input includes both cache buckets; subtract them once per API call.
    // https://github.com/github/copilot-sdk/blob/540dc4e1ccd4aa174e7602465099a2aa93fab176/docs/features/usage-and-billing.md#per-call-token-counts
    let uncached = usage
        .input_tokens
        .get()
        .saturating_sub(usage.cache_read_input_tokens.unwrap_or_default().get())
        .saturating_sub(usage.cache_creation_input_tokens.unwrap_or_default().get());
    usage.input_tokens = TokenCount::new(uncached).unwrap_or_default();
    Ok(usage)
}

fn count(data: &Value, name: &str) -> Result<TokenCount, NodeRunnerError> {
    data[name]
        .as_u64()
        .and_then(|value| TokenCount::new(value).ok())
        .ok_or_else(|| failure("Copilot token usage is invalid or out of range"))
}

fn optional_count(data: &Value, name: &str) -> Result<Option<TokenCount>, NodeRunnerError> {
    if data.get(name).is_none_or(Value::is_null) {
        return Ok(None);
    }
    count(data, name).map(Some)
}

async fn emit(
    rpc: &CopilotRpc<'_>,
    stream: LiveOutputStream,
    text: &str,
) -> Result<(), NodeRunnerError> {
    let safe = safe_provider_text(text, &rpc.redactions);
    let mut remaining = safe.as_str();
    while !remaining.is_empty() {
        let (part, rest) = split_output_chunk(remaining);
        rpc.control.emit(LiveOutput::new(stream, part)?).await?;
        remaining = rest;
    }
    Ok(())
}

fn split_output_chunk(text: &str) -> (&str, &str) {
    let mut end = text.len().min(8 * 1024);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.split_at(end)
}

fn permission(rpc: &mut CopilotRpc<'_>, data: &Value) -> Result<(), NodeRunnerError> {
    if data["resolvedByHook"].as_bool() == Some(true) {
        return Ok(());
    }
    let request_id = data["requestId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| failure("Copilot permission request identity is invalid"))?;
    let request = &data["permissionRequest"];
    let allowed = permission_allowed(request) || super::mcp::approve(&rpc.mcp_servers, data);
    rpc.send_request(
        "session.permissions.handlePendingPermissionRequest",
        json!({
            "sessionId":rpc.session_id, "requestId":request_id,
            "result":{"kind":if allowed {"approve-once"} else {"reject"}},
        }),
    )?;
    Ok(())
}

pub(super) fn permission_allowed(request: &Value) -> bool {
    if request["managedApprovalRequired"].as_bool() == Some(true)
        || request["requestSandboxBypass"].as_bool() == Some(true)
    {
        return false;
    }
    matches!(
        request["kind"].as_str(),
        Some("read" | "url" | "write" | "shell")
    )
}

#[cfg(test)]
#[path = "events/tests.rs"]
mod tests;
