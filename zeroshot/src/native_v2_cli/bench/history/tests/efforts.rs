//! When an effort that the plan does not set counts as a change.
use super::*;

const UNCERTAIN: &str = "a value is unknown or left to the harness";

/// One sample for each value of the agent nodes.
fn with_nodes(nodes: impl IntoIterator<Item = Json>) -> Vec<StoredSample> {
    let samples = nodes.into_iter().zip(1..);
    samples
        .map(|(nodes, number)| sample(number, json!({ "/conditions/nodes": nodes })))
        .collect()
}

fn workers(changes: &[Json]) -> Vec<StoredSample> {
    let nodes = changes
        .iter()
        .map(|changes| json!({"worker": node(changes.clone())}));
    with_nodes(nodes)
}

fn changed(part: &str, earlier: Json, later: Json) -> Json {
    json!({"part": part, "earlier": earlier, "later": later})
}

fn effort_changed(earlier: Json, later: Json) -> Json {
    changed("nodes.worker.effort", earlier, later)
}

fn known(value: &str) -> Json {
    json!({"state": "known", "value": value})
}

fn default() -> Json {
    json!({"state": "harness_default"})
}

#[test]
fn a_harness_that_never_names_its_model_marks_no_sample() {
    let unknown = json!({"resolvedModels": null});
    let history = history(workers(&[unknown.clone(), unknown.clone(), unknown]));
    assert_eq!(changes(&history), [Json::Null, Json::Null, Json::Null]);
    assert!(!history.text().contains('~'));
}

#[test]
fn a_harness_default_may_have_changed_only_where_its_node_did() {
    let version = |version: Json| json!({"harnessVersion": version, "resolvedModels": null});
    let old = || version(json!("0.155.0"));
    let new = || version(json!("0.156.0"));
    let history = history(workers(&[old(), old(), new(), new(), version(Json::Null)]));
    let part = "nodes.worker.harnessVersion";
    assert_eq!(
        changes(&history),
        [
            Json::Null,
            Json::Null,
            json!({"since": id(2),
                "differences": [changed(part, known("0.155.0"), known("0.156.0"))],
                "unconfirmed": [effort_changed(default(), default())]}),
            Json::Null,
            json!({"since": id(4), "differences": [], "unconfirmed": [
                effort_changed(default(), default()),
                changed(part, known("0.156.0"), json!({"state": "unknown"})),
            ]}),
        ]
    );
    let text = history.text();
    for expected in [
        format!(
            "  these may be equal or not, because {UNCERTAIN}\n    \
             nodes.worker.effort  harness default -> harness default\n"
        ),
        format!("may have changed since {}: {UNCERTAIN}\n", id(4)),
    ] {
        assert!(text.contains(&expected), "{expected:?} in {text}");
    }
}

#[test]
fn another_harness_or_model_makes_the_default_uncertain() {
    for (field, value) in [
        ("harness", json!("claude")),
        ("resolvedModels", json!(["other"])),
        ("resolvedModels", Json::Null),
    ] {
        let history = history(workers(&[json!({}), json!({ field: value })]));
        let change = &changes(&history)[1];
        let unconfirmed = change["unconfirmed"].as_array().assert_value();
        let effort = effort_changed(default(), default());
        assert!(unconfirmed.contains(&effort), "{field}: {change}");
    }
    // Another request does not matter while the resolved models are known and equal.
    for field in ["model", "provider"] {
        let history = history(workers(&[json!({}), json!({ field: "other" })]));
        let change = &changes(&history)[1];
        assert_eq!(change["differences"].as_array().map(Vec::len), Some(1));
        assert_eq!(change["unconfirmed"], json!([]), "{field}");
    }
}

#[test]
fn another_request_makes_the_default_uncertain_while_the_models_are_unknown() {
    for (field, before) in [("model", "gpt-5.6"), ("provider", "openai")] {
        let unknown = || json!({"resolvedModels": null});
        let other = || json!({"resolvedModels": null, field: "other"});
        let history = history(workers(&[unknown(), other(), other()]));
        let part = format!("nodes.worker.{field}");
        assert_eq!(
            changes(&history),
            [
                Json::Null,
                json!({"since": id(1),
                    "differences": [changed(&part, known(before), known("other"))],
                    "unconfirmed": [effort_changed(default(), default())]}),
                Json::Null,
            ]
        );
    }
}

#[test]
fn another_request_makes_the_default_uncertain_when_a_node_was_not_reached() {
    let reached = || (json!(["opus-a"]), 1);
    let unreached = || (Json::Null, 0);
    for (earlier, later) in [(reached(), unreached()), (unreached(), reached())] {
        let requesting = |number, model: &str, (models, executions): (Json, u64)| {
            let worker = node(json!({"model": model, "resolvedModels": models}));
            sample(
                number,
                json!({"/conditions/nodes": {"worker": worker}, "/nodes": executed(executions)}),
            )
        };
        let history = history(vec![
            requesting(1, "opus", earlier),
            requesting(2, "other", later),
        ]);
        assert_eq!(
            changes(&history)[1],
            json!({"since": id(1),
                "differences": [changed("nodes.worker.model", known("opus"), known("other"))],
                "unconfirmed": [effort_changed(default(), default())]})
        );
    }
}

/// Three samples whose first and last know the same models. The one between them does not, because
/// it did not report them or did not reach the node.
fn models_known_around(executions: u64, workers: [Json; 3]) -> Vec<StoredSample> {
    let models = [
        (json!(["opus-a"]), 1),
        (Json::Null, executions),
        (json!(["opus-a"]), 1),
    ];
    let samples = workers.into_iter().zip(models).zip(1..);
    samples
        .map(|((changes, (models, executions)), number)| {
            let mut worker = node(changes);
            worker["resolvedModels"] = models;
            sample(
                number,
                json!({"/conditions/nodes": {"worker": worker}, "/nodes": executed(executions)}),
            )
        })
        .collect()
}

/// The last of three samples goes back to an earlier request, and only the first one had an effort.
fn assert_another_request_makes_the_default_uncertain(executions: u64) {
    for (field, before) in [("model", "auto"), ("provider", "openai")] {
        let history = history(models_known_around(
            executions,
            [
                json!({field: before, "effort": "high"}),
                json!({ field: "fixed" }),
                json!({ field: before }),
            ],
        ));
        let part = format!("nodes.worker.{field}");
        assert_eq!(
            changes(&history)[2],
            json!({"since": id(2),
                "differences": [changed(&part, known("fixed"), known(before))],
                "unconfirmed": [effort_changed(default(), default())]})
        );
    }
}

#[test]
fn models_unknown_in_the_closest_sample_leave_the_default_uncertain() {
    assert_another_request_makes_the_default_uncertain(1);
}

#[test]
fn a_closest_sample_that_did_not_reach_the_node_leaves_the_default_uncertain() {
    assert_another_request_makes_the_default_uncertain(0);
}

#[test]
fn models_that_only_an_older_sample_knew_mark_nothing_without_another_request() {
    for executions in [1, 0] {
        let same = || json!({"model": "auto"});
        let history = history(models_known_around(executions, [same(), same(), same()]));
        assert_eq!(changes(&history)[2], Json::Null, "{executions} executions");
    }
}

#[test]
fn a_changed_node_leaves_the_default_of_another_one_unlisted() {
    for (field, before) in [("harnessVersion", "0.155.0"), ("model", "gpt-5.6")] {
        let unknown = || node(json!({"resolvedModels": null}));
        let other = node(json!({"resolvedModels": null, field: "other"}));
        let history = history(with_nodes([
            json!({"code": unknown(), "worker": unknown()}),
            json!({"code": unknown(), "worker": other}),
        ]));
        let part = format!("nodes.worker.{field}");
        assert_eq!(
            changes(&history)[1],
            json!({"since": id(1),
                "differences": [changed(&part, known(before), known("other"))],
                "unconfirmed": [effort_changed(default(), default())]})
        );
    }
}

#[test]
fn a_node_that_was_not_reached_leaves_its_default_unmarked() {
    let reached = |number, models: Json, executions| {
        let worker = node(json!({ "resolvedModels": models }));
        sample(
            number,
            json!({"/conditions/nodes": {"worker": worker}, "/nodes": executed(executions)}),
        )
    };
    let model = || json!(["opus-a"]);
    let same = history(vec![
        reached(1, model(), 1),
        reached(2, Json::Null, 0),
        reached(3, model(), 1),
    ]);
    assert_eq!(changes(&same), [Json::Null, Json::Null, Json::Null]);

    let other = history(vec![
        reached(1, model(), 1),
        reached(2, Json::Null, 0),
        reached(3, json!(["opus-b"]), 1),
    ]);
    let change = &changes(&other)[2];
    assert_eq!(change["differences"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        change["unconfirmed"],
        json!([effort_changed(default(), default())])
    );
}

#[test]
fn a_change_from_or_to_an_effort_that_is_not_set_is_certain() {
    let gateway = |effort: Json| json!({"harness": "pi", "provider": "gateway", "effort": effort, "resolvedModels": null});
    let disabled = json!({"state": "reasoning_not_enabled"});
    for (before, after, change) in [
        (
            json!({}),
            json!({"effort": "high"}),
            [default(), known("high")],
        ),
        (
            json!({"effort": "high"}),
            json!({}),
            [known("high"), default()],
        ),
        (
            gateway(Json::Null),
            gateway(json!("high")),
            [disabled.clone(), known("high")],
        ),
        (gateway(Json::Null), json!({}), [disabled, default()]),
    ] {
        let history = history(workers(&[before.clone(), before, after.clone(), after]));
        let changes = changes(&history);
        assert_eq!([&changes[1], &changes[3]], [&Json::Null, &Json::Null]);
        let differences = changes[2]["differences"].as_array().assert_value();
        let [earlier, later] = change;
        let expected = effort_changed(earlier, later);
        assert!(differences.contains(&expected), "{differences:?}");
    }
}

#[test]
fn reasoning_that_stays_disabled_is_never_listed() {
    let version =
        |version: &str| json!({"harness": "pi", "provider": "gateway", "harnessVersion": version});
    let history = history(workers(&[version("1.8.0"), version("1.9.0")]));
    let change = &changes(&history)[1];
    assert_eq!(change["differences"].as_array().map(Vec::len), Some(1));
    assert_eq!(change["unconfirmed"], json!([]));
}

#[test]
fn the_effort_of_a_new_node_is_certainly_new() {
    let worker = || json!({"worker": node(json!({}))});
    let history = history(with_nodes([json!({}), worker(), worker()]));
    let changes = changes(&history);
    let differences = changes[1]["differences"].as_array().assert_value();
    let added = effort_changed(json!({"state": "absent"}), default());
    assert!(differences.contains(&added), "{differences:?}");
    assert_eq!(changes[2], Json::Null);
}

#[test]
fn one_row_stands_for_all_agent_nodes_that_changed_alike() {
    let all = |changes: [Json; 3]| {
        let [first, second, third] = changes.map(node);
        json!({"acceptance": first, "code": second, "worker": third})
    };
    let alike = |changes: Json| all([changes.clone(), changes.clone(), changes]);
    let high = || json!({"effort": "high"});
    let row = "effort (all 3 agent nodes)  harness default -> ";
    let efforts = |change: &Json, list: &str| {
        let parts = change[list].as_array().assert_value();
        let names = parts.iter().filter_map(|part| part["part"].as_str());
        names.filter(|name| name.ends_with(".effort")).count()
    };

    let certain = history(with_nodes([alike(json!({})), alike(high())]));
    assert_eq!(efforts(&changes(&certain)[1], "differences"), 3);
    let text = certain.text();
    assert!(text.contains(&format!("    {row}high\n")), "{text}");
    assert!(!text.contains(".effort"), "{text}");

    let updated = json!({"harnessVersion": "0.156.0"});
    let possible = history(with_nodes([alike(json!({})), alike(updated.clone())]));
    assert_eq!(efforts(&changes(&possible)[1], "unconfirmed"), 3);
    let text = possible.text();
    let expected = format!("    {row}harness default\n");
    assert!(text.contains(&expected), "{text}");
    assert_eq!(text.matches("harnessVersion").count(), 3, "{text}");
    let change = document(&possible)["samples"][1]["conditionsChange"].clone();
    assert_eq!(change.as_object().map(serde_json::Map::len), Some(3));

    // Not all of them changed, or not in the same way.
    for (later, listed) in [
        (all([high(), high(), json!({})]), 2),
        (all([high(), high(), json!({"effort": "low"})]), 3),
        (all([high(), high(), updated]), 3),
    ] {
        let text = history(with_nodes([alike(json!({})), later])).text();
        assert!(!text.contains("agent nodes)"), "{text}");
        assert_eq!(text.matches(".effort ").count(), listed, "{text}");
    }
    let new = history(with_nodes([json!({}), alike(json!({}))])).text();
    assert_eq!(new.matches(".effort ").count(), 3, "{new}");
}
