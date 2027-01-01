//! One agent configuration in place of all agents of an exact plan.
use openengine_cluster_protocol::SessionScope;
use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::{Value, json};

use super::*;

/// A plan with every kind of binding, whose agents have nothing in common.
fn base() -> RuntimePlan {
    let plan = json!({
        "harness": "codex",
        "provider": "openai",
        "size": "small",
        "maxConcurrency": 3,
        "workspaceCheckpoints": false,
        "activeMemory": {"repository": false, "graph": false},
        "globalAgents": {"postmortem": {"enabled": false}},
        "nodes": {
            "writer": {
                "kind": "agent",
                "lane": {"harness": "claude", "provider": "anthropic"},
                "model": "opus",
                "effort": "max",
                "contextWindow": 200_000,
                "maxTokens": 32_000,
                "sessionScope": "node_instance",
                "connections": {"anthropic": ["ANTHROPIC_API_KEY"]},
            },
            "reviewer": {"kind": "agent", "model": "gpt-5.6", "effort": "low"},
            "script": {
                "kind": "script",
                "command": ["make", "test"],
                "connections": {"registry": ["REGISTRY_TOKEN"]},
            },
            "decision": {
                "kind": "decision",
                "api": "systemone",
                "model": "jev-1.14.0",
                "minProbability": 0.85,
                "uncertainLabel": "uncertain",
                "connections": {"decisions": ["DECISION_ENDPOINT", "DECISION_API_KEY"]},
            },
            "request": {"kind": "request"},
            "push": {"kind": "git_delivery", "pullRequestFeedback": "ignore"},
            "comment": {"kind": "comment_delivery"},
            "issue": {"kind": "issue_delivery", "maxIssues": 2},
        },
    });
    serde_json::from_value(plan).assert_value()
}

fn uniform(more: Value) -> UniformRuntimePlan {
    let mut config = json!({
        "harness": "pi",
        "provider": "openrouter",
        "model": "z-ai/glm-5",
        "effort": "medium",
        "connections": {"openrouter": ["OPENROUTER_API_KEY"]},
    });
    let fields = config.as_object_mut().assert_value();
    fields.extend(more.as_object().assert_value().clone());
    serde_json::from_value(config).assert_value()
}

fn binding<'a>(plan: &'a RuntimePlan, name: &str) -> &'a NodeRuntimeBinding {
    &plan.nodes()[&NodeName::new(name).assert_value()]
}

fn expected_agent(session_scope: SessionScope) -> NodeRuntimeBinding {
    let agent = json!({
        "kind": "agent",
        "model": "z-ai/glm-5",
        "effort": "medium",
        "sessionScope": session_scope,
        "connections": {"openrouter": ["OPENROUTER_API_KEY"]},
    });
    serde_json::from_value(agent).assert_value()
}

#[test]
fn different_agents_become_one_configuration_and_keep_their_session_scope() {
    let plan = replace_agents(uniform(json!({})), base());
    // Equality covers the lane, limits and connections of the replaced binding as well.
    let writer = expected_agent(SessionScope::NodeInstance);
    let reviewer = expected_agent(SessionScope::Execution);
    assert_eq!(binding(&plan, "writer"), &writer);
    assert_eq!(binding(&plan, "reviewer"), &reviewer);
    assert_eq!(plan.effective_lane(&writer), Some(plan.lane()));
}

#[test]
fn a_stated_session_scope_applies_to_every_agent() {
    for scope in [SessionScope::Execution, SessionScope::NodeInstance] {
        let plan = replace_agents(uniform(json!({"sessionScope": scope})), base());
        for node in ["writer", "reviewer"] {
            assert_eq!(binding(&plan, node), &expected_agent(scope), "{node}");
        }
    }
}

#[test]
fn bindings_without_an_agent_stay() {
    let base = base();
    let plan = replace_agents(uniform(json!({})), base.clone());
    assert_eq!(plan.nodes().len(), base.nodes().len());
    for node in ["script", "decision", "request", "push", "comment", "issue"] {
        assert_eq!(binding(&plan, node), binding(&base, node), "{node}");
    }
}

#[test]
fn settings_of_the_whole_run_come_from_the_uniform_config() {
    let stated = json!({
        "size": "large",
        "maxConcurrency": 5,
        "workspaceCheckpoints": false,
        "activeMemory": {"repository": true, "graph": false},
        "globalAgents": {"postmortem": {"enabled": false}},
    });
    for more in [stated, json!({})] {
        let config = uniform(more);
        let mut plan = replace_agents(config.clone(), base());
        plan.nodes_mut().clear();
        // Omitted settings have the defaults of the format and not the values of the base plan.
        assert_eq!(plan, config.into_runtime_plan(BTreeMap::new()));
        assert_ne!(plan.max_concurrency, base().max_concurrency);
    }
    let defaults = replace_agents(uniform(json!({})), base());
    assert!(defaults.workspace_checkpoints);
    assert_eq!(defaults.size, None);
}
