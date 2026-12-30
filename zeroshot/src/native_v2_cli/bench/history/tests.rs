use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::{Value as Json, json};

use super::super::test_support::samples::{check, failed_check, id, not_graded, passed, review, sample};
use super::*;

const VERSION: &str = "/conditions/nodes/worker/harnessVersion";
const RESOLVED: &str = "/conditions/nodes/worker/resolvedModels";

fn history(samples: Vec<StoredSample>) -> History {
    let stored = StoredSamples {
        samples,
        unreadable: Vec::new(),
    };
    History::new("fix", stored).assert_value()
}

fn document(history: &History) -> Json {
    serde_json::to_value(history).assert_value()
}

#[test]
fn a_change_of_the_conditions_is_marked_once_and_across_unknown_ones() {
    let history = history(vec![
        sample(1, json!({"/conditions": null})),
        sample(2, json!({})),
        sample(3, json!({})),
        // An earlier version stored only this, with a fingerprint that says nothing.
        sample(4, json!({"/conditions": {"delivery": "local"}})),
        sample(5, json!({VERSION: "0.156.0"})),
        sample(6, json!({VERSION: "0.156.0"})),
    ]);
    let entries = document(&history);
    let changes: Vec<_> = (0..6)
        .map(|index| entries["samples"][index]["conditionsChange"].clone())
        .collect();
    let mut expected = vec![Json::Null; 6];
    expected[4] = json!({"since": id(3), "differences": [{
        "part": "nodes.worker.harnessVersion",
        "earlier": {"state": "known", "value": "0.155.0"},
        "later": {"state": "known", "value": "0.156.0"},
    }], "unconfirmed": []});
    assert_eq!(changes, expected);
    for (index, known) in [false, true, true, false, true, true]
        .into_iter()
        .enumerate()
    {
        let fingerprint = &entries["samples"][index]["fingerprint"];
        assert_eq!(fingerprint.is_string(), known, "{index}: {fingerprint}");
    }

    let text = history.text();
    assert_eq!(text.matches("conditions unknown").count(), 2, "{text}");
    let marks = text.matches("conditions changed since").count();
    assert_eq!(marks, 1, "{text}");
    let mark = format!("conditions changed since {}\n", id(3));
    assert!(text.contains(&mark), "{text}");
    assert!(!text.contains("may "), "{text}");
    assert!(
        text.contains("nodes.worker.harnessVersion  0.155.0 -> 0.156.0"),
        "{text}"
    );
}

#[test]
fn an_unknown_value_and_a_missing_node_are_told_apart() {
    let node = json!({"harness": "codex", "harnessVersion": null, "provider": "openai",
        "model": "m", "effort": null});
    let history = history(vec![
        sample(1, json!({"/conditions/nodes/worker/effort": null})),
        sample(
            2,
            json!({VERSION: null, "/conditions/nodes/worker/effort": null,
                "/conditions/nodes/second": node}),
        ),
    ]);
    let change = &document(&history)["samples"][1]["conditionsChange"];
    let find = |list: &str, part: &str| {
        let parts = change[list].as_array().assert_value();
        parts.iter().find(|changed| changed["part"] == part)
    };
    // It is unknown on both sides, so nobody can tell.
    for list in ["differences", "unconfirmed"] {
        assert_eq!(find(list, "nodes.worker.effort"), None, "{list}");
    }
    let version = find("unconfirmed", "nodes.worker.harnessVersion").assert_value();
    assert_eq!(version["later"], json!({"state": "unknown"}));
    assert_eq!(find("differences", "nodes.worker.harnessVersion"), None);
    let second = find("differences", "nodes.second.harnessVersion").assert_value();
    assert_eq!(second["earlier"], json!({"state": "absent"}));
    assert_eq!(second["later"], json!({"state": "unknown"}));
}

#[test]
fn a_value_that_is_only_unknown_is_no_certain_change() {
    let history = history(vec![
        sample(1, json!({})),
        sample(2, json!({VERSION: null})),
        sample(3, json!({})),
    ]);
    let entries = document(&history);
    let known = json!({"state": "known", "value": "0.155.0"});
    let unknown = json!({"state": "unknown"});
    for (index, earlier, later) in [(1, &known, &unknown), (2, &unknown, &known)] {
        assert_eq!(
            entries["samples"][index]["conditionsChange"],
            json!({"since": id(index as u64), "differences": [], "unconfirmed": [{
                "part": "nodes.worker.harnessVersion",
                "earlier": earlier,
                "later": later,
            }]})
        );
    }

    let text = history.text();
    assert_eq!(text.matches("may have changed since").count(), 2, "{text}");
    assert!(!text.contains("conditions changed since"), "{text}");
    for expected in [
        format!("may have changed since {}: a value is unknown\n", id(1)),
        "nodes.worker.harnessVersion  0.155.0 -> unknown".to_owned(),
        format!("may have changed since {}: a value is unknown\n", id(2)),
        "nodes.worker.harnessVersion  unknown -> 0.155.0".to_owned(),
    ] {
        assert!(text.contains(&expected), "{expected:?} in {text}");
    }
}

#[test]
fn another_model_behind_the_same_name_is_a_change_and_an_unrecorded_one_may_be() {
    // As stored before resolved models were recorded, with the fingerprint of that time.
    let mut earlier = sample(1, json!({RESOLVED: null}));
    earlier.sample.fingerprint = Some(serde_json::from_value(json!("f".repeat(64))).assert_value());
    let history = history(vec![
        earlier,
        sample(2, json!({RESOLVED: ["opus-a"]})),
        sample(3, json!({RESOLVED: ["opus-b"]})),
    ]);
    let entries = document(&history);
    assert_eq!(entries["samples"][0]["fingerprint"], "f".repeat(64));
    let part = |earlier: Json, later: Json| json!([{"part": "nodes.worker.resolvedModels", "earlier": earlier, "later": later}]);
    let known = |model: &str| json!({"state": "known", "value": [model]});
    let unknown = json!({"state": "unknown"});
    assert_eq!(
        entries["samples"][1]["conditionsChange"],
        json!({"since": id(1), "differences": [], "unconfirmed": part(unknown, known("opus-a"))})
    );
    assert_eq!(
        entries["samples"][2]["conditionsChange"],
        json!({"since": id(2), "differences": part(known("opus-a"), known("opus-b")),
            "unconfirmed": []})
    );
    let text = history.text();
    for expected in [
        "nodes.worker.resolvedModels  unknown -> opus-a\n",
        "nodes.worker.resolvedModels  opus-a -> opus-b\n",
    ] {
        assert!(text.contains(expected), "{expected:?} in {text}");
    }
}

#[test]
fn certain_and_possible_changes_are_listed_apart() {
    let history = history(vec![
        sample(1, json!({})),
        sample(
            2,
            json!({VERSION: null, "/conditions/nodes/worker/model": "other"}),
        ),
    ]);
    let change = &document(&history)["samples"][1]["conditionsChange"];
    let parts = |list: &str| -> Vec<_> {
        let parts = change[list].as_array().assert_value();
        parts
            .iter()
            .map(|changed| changed["part"].clone())
            .collect()
    };
    assert_eq!(parts("differences"), ["nodes.worker.model"]);
    assert_eq!(parts("unconfirmed"), ["nodes.worker.harnessVersion"]);

    let text = history.text();
    let positions = [
        &format!("~ The starting conditions changed since {}\n", id(1)),
        "    nodes.worker.model  ",
        "  these may be equal or not, because a value is unknown\n",
        "    nodes.worker.harnessVersion  0.155.0 -> unknown\n",
    ]
    .map(|expected| text.find(expected));
    assert!(
        positions.iter().all(Option::is_some),
        "{positions:?} in {text}"
    );
    assert!(positions.is_sorted(), "{positions:?} in {text}");
}

#[test]
fn a_change_of_the_task_is_marked() {
    let other = json!({"/scenario/digest": "9".repeat(64)});
    let history = history(vec![
        sample(1, json!({})),
        sample(2, other.clone()),
        sample(3, other),
    ]);
    let entries = document(&history);
    assert_eq!(entries["samples"][0]["taskChange"], Json::Null);
    assert_eq!(
        entries["samples"][1]["taskChange"],
        json!({"since": id(1), "earlier": "a".repeat(64), "later": "9".repeat(64)})
    );
    assert_eq!(entries["samples"][2]["taskChange"], Json::Null);
    let text = history.text();
    assert_eq!(text.matches("task changed since").count(), 1, "{text}");
    let mark = format!("task changed since {}:", id(1));
    assert!(text.contains(&mark), "{text}");
}

#[test]
fn a_sample_is_shown_with_all_that_is_known() {
    let history = history(vec![sample(
        7,
        json!({
            "/role": "experiment",
            "/experiment": "terse \u{1b}[31mprompt",
            "/tags": {"build\n": "3f\u{7}"},
            "/outcome": {"status": "failed", "reason": "lost\r"},
            "/wallTimeMs": 905_000,
            "/tokenUsage": {"inputTokens": 330_000, "outputTokens": 24_000, "complete": false},
            "/gradings": [check('b', failed_check()), check('b', not_graded()),
                review('c', [1, 0, 2])],
        }),
    )]);
    let text = history.text();
    for expected in [
        "Scenario fix: 1 sample, oldest first",
        "2026-12-28 09:00:00 UTC",
        &id(7),
        "experiment \"terse \\u{1b}[31mprompt\"",
        "failed: lost\\r",
        "tags: build\\n=3f\\u{7}",
        "wallTimeMs 15m 05s",
        "delivery.timeMs 0ms",
        "cost.usd unknown",
        "time: totalMs unknown",
        "tokenUsage: inputTokens 330,000*",
        "* incomplete",
        "check bbbbbbbbbbbb: failed with exit code 1",
        "check bbbbbbbbbbbb: no result: interrupted",
        "review cccccccccccc: 1 high, 0 medium, 2 low",
    ] {
        assert!(text.contains(expected), "{expected:?} in {text}");
    }
    let controls = |character: char| character.is_control() && character != '\n';
    assert!(!text.contains(controls), "{text:?}");

    let entry = &document(&history)["samples"][0];
    assert_eq!(entry["experiment"], "terse \u{1b}[31mprompt");
    assert_eq!(
        entry["measurements"]["tokenUsage.inputTokens"],
        json!({"value": 330_000, "incomplete": true})
    );
    assert_eq!(
        entry["measurements"]["cost.usd"],
        json!({"value": null, "incomplete": false})
    );
    assert_eq!(entry["gradings"][1]["result"], not_graded());
    // The graph and the plan would hide everything else.
    assert!(!entry.to_string().contains("\"spec\""), "{entry}");
}

#[test]
fn measurements_of_different_samples_are_aligned() {
    let history = history(vec![
        sample(
            1,
            json!({"/wallTimeMs": 5, "/gradings": [check('a', passed())]}),
        ),
        sample(2, json!({"/wallTimeMs": 90_000_000})),
    ]);
    let text = history.text();
    let columns: Vec<_> = text
        .lines()
        .filter_map(|line| line.find("delivery.timeMs"))
        .collect();
    assert_eq!(columns.len(), 2, "{text}");
    assert_eq!(columns[0], columns[1], "{text}");
}

#[test]
fn without_samples_the_command_that_makes_one_is_named() {
    let history = history(Vec::new());
    assert_eq!(document(&history)["samples"], json!([]));
    let text = history.text();
    assert!(text.contains("0 samples"), "{text}");
    assert!(text.contains("`zeroshot bench run fix`"), "{text}");
}
