//! How efforts that the plan does not set are compared and shown.
use super::*;

const PART: &str = "nodes.worker.effort";
/// How the note names it.
const NOTED: &str = "nodes.worker.effort (harness default)";
const UNCONFIRMED: &str =
    "Cannot be confirmed as equal, because a value is unknown or left to the harness: ";

/// The parts in the note about those that nobody can confirm, with what stands in brackets behind them.
fn noted(text: &str) -> Vec<&str> {
    let notes = notes_of(text);
    let mut parts = notes
        .iter()
        .filter_map(|note| note.strip_prefix(UNCONFIRMED));
    let listed = parts.next().map(|parts| parts.split(", ").collect());
    assert_eq!(parts.next(), None, "{text}");
    listed.unwrap_or_default()
}

/// A sample with these agent nodes.
fn nodes(nodes: Value) -> Value {
    json!({ "/conditions/nodes": nodes })
}

fn one(changes: Value) -> Value {
    nodes(json!({"worker": node(changes)}))
}

fn pi_gateway(changes: Value) -> Value {
    node(with(
        changes,
        &json!({"harness": "pi", "provider": "gateway"}),
    ))
}

/// Compares one sample with one of the experiment.
fn pair(baseline: Value, experimental: Value) -> (Value, String) {
    let samples = vec![sample(1, baseline), experiment(2, experimental)];
    compared(EXPERIMENT, samples)
}

/// The parts of this list whose name ends with `.effort`.
fn listed_efforts(document: &Value, list: &str) -> Vec<String> {
    let parts = document["conditions"][list].as_array().assert_value();
    let names = parts.iter().filter_map(|part| part["part"].as_str());
    names
        .filter(|name| name.ends_with(".effort"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_known_effort_differs_from_every_other_one() {
    let high = known(json!("high"), 1);
    let default = state("harness_default", 1);
    let disabled = state("reasoning_not_enabled", 1);
    let gateway = |effort: Value| nodes(json!({"worker": pi_gateway(json!({"effort": effort}))}));
    for (baseline, experimental, values, row) in [
        (
            one(json!({"effort": "high"})),
            one(json!({"effort": "low"})),
            [high.clone(), known(json!("low"), 1)],
            ["high", "low"],
        ),
        (
            one(json!({})),
            one(json!({"effort": "high"})),
            [default.clone(), high.clone()],
            ["harness default", "high"],
        ),
        (
            gateway(Value::Null),
            gateway(json!("high")),
            [disabled.clone(), high],
            ["reasoning not enabled", "high"],
        ),
        (
            gateway(Value::Null),
            one(json!({})),
            [disabled, default],
            ["reasoning not enabled", "harness default"],
        ),
    ] {
        for swapped in [false, true] {
            let (mut sides, mut values, mut row) = (
                [baseline.clone(), experimental.clone()],
                values.clone(),
                row,
            );
            if swapped {
                sides.reverse();
                values.reverse();
                row.reverse();
            }
            let [baseline, experimental] = sides;
            let (document, text) = pair(baseline, experimental);
            let differences = &document["conditions"]["differences"];
            assert_eq!(
                *part(differences, PART).assert_value(),
                json!({"part": PART, "inFingerprint": true,
                    "baseline": [values[0]], "compared": [values[1]]})
            );
            assert_eq!(listed_efforts(&document, "unconfirmed").len(), 0);
            let line = text.lines().find(|line| line.contains(PART)).assert_value();
            let cells: Vec<_> = line.split("  ").map(str::trim).collect();
            let cells: Vec<_> = cells.into_iter().filter(|cell| !cell.is_empty()).collect();
            assert_eq!(cells, [PART, row[0], row[1]], "{text}");
        }
    }
}

#[test]
fn a_harness_default_is_equal_only_when_everything_behind_it_is() {
    let (document, text) = pair(one(json!({})), one(json!({})));
    for list in ["differences", "unconfirmed"] {
        assert_eq!(document["conditions"][list], json!([]), "{list}");
    }
    assert_contains(&text, &["nothing differs"]);
    assert!(!text.contains("harness default"), "{text}");

    let unreached = with(
        one(json!({"resolvedModels": null})),
        &json!({"/nodes": executed(0)}),
    );
    let version = || one(json!({"harnessVersion": null}));
    let models = || one(json!({"resolvedModels": null}));
    for (baseline, experimental) in [
        (version(), version()),
        (one(json!({})), version()),
        (one(json!({})), one(json!({"harnessVersion": "0.156.0"}))),
        (models(), models()),
        (one(json!({})), models()),
        (one(json!({})), one(json!({"resolvedModels": ["other"]}))),
        (one(json!({})), unreached.clone()),
        (unreached.clone(), unreached),
        (one(json!({})), one(json!({"harness": "claude"}))),
    ] {
        let (document, text) = pair(baseline, experimental);
        let conditions = &document["conditions"];
        assert_eq!(
            *part(&conditions["unconfirmed"], PART).assert_value(),
            json!({"part": PART, "inFingerprint": true,
                "baseline": [state("harness_default", 1)],
                "compared": [state("harness_default", 1)]})
        );
        assert_eq!(listed_efforts(&document, "differences").len(), 0);
        assert!(noted(&text).contains(&NOTED), "{text}");
        assert!(!above_notes(&text).contains(PART), "{text}");
        assert!(!text.contains("nothing differs"), "{text}");
    }
}

#[test]
fn the_note_tells_a_harness_default_from_an_unknown_value() {
    let version = || one(json!({"harnessVersion": null}));
    let (_, text) = pair(version(), version());
    let expected = "Cannot be confirmed as equal, because a value is unknown or left to the harness: \
                    nodes.worker.effort (harness default), nodes.worker.harnessVersion";
    assert_eq!(notes_of(&text).last(), Some(&expected), "{text}");
    assert_eq!(noted(&text), [NOTED, "nodes.worker.harnessVersion"]);
}

#[test]
fn another_harness_is_different_while_its_default_effort_is_unconfirmed() {
    let other = json!({"harness": "claude", "provider": "anthropic",
        "harnessVersion": "2.1.318", "resolvedModels": ["claude-opus-5-6"]});
    let (document, _) = pair(one(json!({})), one(other));
    let conditions = &document["conditions"];
    let harness = part(&conditions["differences"], "nodes.worker.harness").assert_value();
    assert_eq!(harness["baseline"], json!([known(json!("codex"), 1)]));
    assert_eq!(harness["compared"], json!([known(json!("claude"), 1)]));
    assert_eq!(listed_efforts(&document, "unconfirmed"), [PART]);
}

#[test]
fn reasoning_that_is_not_enabled_is_equal_whatever_the_harness_and_model_are() {
    let gateway = |changes: Value| nodes(json!({"worker": pi_gateway(changes)}));
    for changes in [
        json!({}),
        json!({"harnessVersion": "1.9.0", "resolvedModels": ["other"]}),
        json!({"harnessVersion": null, "resolvedModels": null}),
    ] {
        let (document, text) = pair(gateway(json!({})), gateway(changes));
        for list in ["differences", "unconfirmed"] {
            assert_eq!(listed_efforts(&document, list).len(), 0, "{text}");
        }
        assert!(!text.contains("effort"), "{text}");
    }
}

#[test]
fn a_mixed_baseline_counts_a_harness_default_once() {
    let version = |version: &str| one(json!({ "harnessVersion": version }));
    let (document, text) = compared(
        EXPERIMENT,
        vec![
            sample(1, version("0.155.0")),
            sample(2, version("0.156.0")),
            sample(3, version("0.157.0")),
            experiment(4, version("0.157.0")),
        ],
    );
    let effort = part(&document["conditions"]["unconfirmed"], PART).assert_value();
    assert_eq!(effort["baseline"], json!([state("harness_default", 3)]));
    assert_eq!(effort["compared"], json!([state("harness_default", 1)]));
    assert_eq!(noted(&text), [NOTED]);
}

fn three(changes: [Value; 3]) -> Value {
    let [first, second, third] = changes.map(node);
    nodes(json!({"acceptance": first, "code": second, "worker": third}))
}

const THREE: [&str; 3] = [
    "nodes.acceptance.effort",
    "nodes.code.effort",
    "nodes.worker.effort",
];

#[test]
fn one_row_stands_for_all_agent_nodes_that_are_alike() {
    let unknown = || json!({"resolvedModels": null});
    let effort = |effort: &str| json!({ "effort": effort });
    let all = |changes: Value| three([changes.clone(), changes.clone(), changes]);
    const ROW: &str = "effort (all 3 agent nodes)";
    const NOTED_ROW: &str = "effort (all 3 agent nodes) (harness default)";
    for (list, experimental, rows) in [
        ("unconfirmed", all(unknown()), &[][..]),
        (
            "differences",
            all(effort("high")),
            &["            harness default     high"],
        ),
    ] {
        let (document, text) = pair(all(unknown()), experimental);
        assert_eq!(listed_efforts(&document, list), THREE);
        let shown: Vec<_> = text
            .lines()
            .filter_map(|line| line.strip_prefix(ROW))
            .collect();
        assert_eq!(shown, rows, "{text}");
        assert_eq!(noted(&text).contains(&NOTED_ROW), rows.is_empty(), "{text}");
        assert!(!text.contains(".effort"), "{text}");
        // The number of agent nodes is only for the text.
        assert_eq!(
            document["conditions"].as_object().map(serde_json::Map::len),
            Some(3)
        );
    }
}

#[test]
fn nodes_that_are_not_all_alike_keep_their_own_rows() {
    let default = || json!({"resolvedModels": null});
    let effort = |effort: &str| json!({ "effort": effort });
    let missing = nodes(json!({"acceptance": node(default()), "code": node(default())}));
    for (baseline, experimental, differences, unconfirmed) in [
        // Every node has another effort.
        (
            three([effort("low"), effort("medium"), default()]),
            three([effort("high"), effort("high"), effort("high")]),
            &THREE[..],
            &[][..],
        ),
        // One is certain, the others are not.
        (
            three([effort("low"), default(), default()]),
            three([effort("high"), default(), default()]),
            &THREE[..1],
            &THREE[1..],
        ),
        // One is equal and therefore not listed.
        (
            three([effort("high"), default(), default()]),
            three([effort("high"), default(), default()]),
            &[],
            &THREE[1..],
        ),
        // One is missing.
        (
            three([default(), default(), default()]),
            missing,
            &THREE[2..],
            &THREE[..2],
        ),
        // One goes the other way.
        (
            three([effort("low"), effort("low"), effort("high")]),
            three([effort("high"), effort("high"), effort("low")]),
            &THREE,
            &[],
        ),
    ] {
        let (document, text) = pair(baseline, experimental);
        assert_eq!(listed_efforts(&document, "differences"), differences);
        assert_eq!(listed_efforts(&document, "unconfirmed"), unconfirmed);
        assert!(!text.contains("agent nodes)"), "{text}");
        let above = above_notes(&text);
        let rows = |part: &&&str| above.lines().any(|line| line.starts_with(**part));
        assert!(differences.iter().all(|part| rows(&part)), "{text}");
        let in_note: Vec<_> = noted(&text)
            .into_iter()
            .filter(|part| part.contains(".effort"))
            .collect();
        let expected: Vec<_> = unconfirmed
            .iter()
            .map(|part| format!("{part} (harness default)"))
            .collect();
        assert_eq!(in_note, expected, "{text}");
        let listed = differences.len() + unconfirmed.len();
        assert_eq!(text.matches(".effort").count(), listed, "{text}");
    }
}

#[test]
fn nodes_that_only_one_side_has_keep_their_own_rows() {
    let both = json!({"code": node(json!({})), "worker": node(json!({}))});
    let (document, text) = pair(nodes(json!({})), nodes(both));
    assert_eq!(listed_efforts(&document, "differences"), THREE[1..]);
    let effort = part(&document["conditions"]["differences"], PART).assert_value();
    assert_eq!(effort["baseline"], json!([state("absent", 1)]));
    assert_eq!(effort["compared"], json!([state("harness_default", 1)]));
    assert!(!text.contains("agent nodes)"), "{text}");
}

fn reviewed(nodes: Value) -> Value {
    let mut grading = review('c', [1, 0, 0]);
    grading["conditions"]["nodes"] = nodes;
    json!({ "/gradings": [grading] })
}

#[test]
fn a_grader_names_the_efforts_that_its_fingerprint_does_not_confirm() {
    let default = || node(json!({"harnessVersion": null}));
    let entry =
        |name: &str| json!({"part": format!("nodes.{name}.effort"), "state": "harness_default"});
    for (nodes, efforts, unknown, line) in [
        (json!({"a": node(json!({}))}), json!([]), 0, None),
        (
            json!({"a": pi_gateway(json!({"harnessVersion": null, "resolvedModels": null}))}),
            json!([]),
            2,
            None,
        ),
        (
            json!({"a": default()}),
            json!([entry("a")]),
            1,
            Some("nodes.a.effort is harness default"),
        ),
        (
            json!({"a": default(), "b": default(), "c": default()}),
            json!([entry("a"), entry("b"), entry("c")]),
            3,
            Some("effort (all 3 agent nodes) is harness default"),
        ),
        (
            json!({"a": default(), "b": default(), "c": node(json!({"effort": "high"}))}),
            json!([entry("a"), entry("b")]),
            2,
            Some("nodes.a.effort is harness default, nodes.b.effort is harness default"),
        ),
    ] {
        let (document, text) = pair(reviewed(nodes.clone()), reviewed(nodes));
        let group = &document["gradings"]["groups"][0];
        assert_eq!(group["unconfirmedEfforts"], efforts);
        let parts = group["unknownParts"].as_array().assert_value();
        assert_eq!(parts.len(), unknown, "{parts:?}");
        assert!(!group["unknownParts"].to_string().contains("effort"));
        assert_eq!(group.get("efforts"), None);
        let shown = text.lines().find_map(|line| {
            line.strip_prefix("review cccccccccccc: cannot be confirmed as equal: ")
        });
        assert_eq!(shown, line, "{text}");
    }
}
