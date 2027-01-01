use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::{Value as Json, json};

use super::super::test_support::samples::{
    check, executed, failed_check, id, node, not_graded, passed, review, sample,
};
use super::*;

#[path = "tests/efforts.rs"]
mod efforts;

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
    // Nobody knows whether the unknown version has the same default.
    let default = json!({"state": "harness_default"});
    let effort = find("unconfirmed", "nodes.worker.effort").assert_value();
    assert_eq!([&effort["earlier"], &effort["later"]], [&default, &default]);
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
    assert_eq!(
        changes(&history),
        [
            Json::Null,
            json!({"since": id(1), "differences": [], "unconfirmed": [{
                "part": "nodes.worker.harnessVersion",
                "earlier": {"state": "known", "value": "0.155.0"},
                "later": {"state": "unknown"},
            }]}),
            // The same as in the first sample.
            Json::Null,
        ]
    );

    let text = history.text();
    assert_eq!(text.matches("may have changed since").count(), 1, "{text}");
    assert!(!text.contains("conditions changed since"), "{text}");
    for expected in [
        format!(
            "may have changed since {}: a value is unknown or left to the harness\n",
            id(1)
        ),
        "nodes.worker.harnessVersion  0.155.0 -> unknown\n".to_owned(),
    ] {
        assert!(text.contains(&expected), "{expected:?} in {text}");
    }
}

/// The change of the conditions at each sample.
fn changes(history: &History) -> Vec<Json> {
    let entries = document(history);
    let samples = entries["samples"].as_array().assert_value();
    let changes = samples
        .iter()
        .map(|entry| entry["conditionsChange"].clone());
    changes.collect()
}

/// One sample for each value of the worker's resolved models. `None` is a run that did not reach it.
fn answered(models: &[Option<Json>]) -> Vec<StoredSample> {
    let samples = models.iter().zip(1..).map(|(models, number)| {
        let executions = u64::from(models.is_some());
        sample(
            number,
            json!({RESOLVED: models, "/nodes": executed(executions)}),
        )
    });
    samples.collect()
}

fn models_changed(earlier: Json, later: Json) -> Json {
    json!({"part": "nodes.worker.resolvedModels", "earlier": earlier, "later": later})
}

fn known_model(model: &str) -> Json {
    json!({"state": "known", "value": [model]})
}

#[test]
fn a_value_is_compared_with_the_last_one_that_was_known() {
    let unknown = json!({"state": "unknown"});
    let lost = json!({"since": id(1), "differences": [],
        "unconfirmed": [models_changed(known_model("opus-a"), unknown)]});

    let (a, b) = (Some(json!(["opus-a"])), Some(json!(["opus-b"])));
    let other = history(answered(&[a.clone(), Some(Json::Null), b]));
    let mut changed = models_changed(known_model("opus-a"), known_model("opus-b"));
    changed["since"] = json!(id(1));
    let certain = json!({"since": id(2), "differences": [changed], "unconfirmed": []});
    assert_eq!(changes(&other), [Json::Null, lost.clone(), certain]);
    let text = other.text();
    let expected = format!(
        "~ The starting conditions changed since {}\n    \
         nodes.worker.resolvedModels  opus-a -> opus-b (since {})\n",
        id(2),
        id(1)
    );
    assert!(text.contains(&expected), "{expected:?} in {text}");

    let same = history(answered(&[a.clone(), Some(Json::Null), a]));
    assert_eq!(changes(&same), [Json::Null, lost, Json::Null]);
}

#[test]
fn a_value_that_stays_unknown_is_not_listed_again() {
    let mut samples = answered(&[Some(json!(["opus-a"])), Some(Json::Null)]);
    samples.push(sample(
        3,
        json!({RESOLVED: null, "/nodes": executed(1), VERSION: "0.156.0"}),
    ));
    let change = &changes(&history(samples))[2];
    assert_eq!(change["unconfirmed"], json!([]));
    let differences = change["differences"].as_array().assert_value();
    assert_eq!(differences.len(), 1, "{differences:?}");
    assert_eq!(differences[0]["part"], "nodes.worker.harnessVersion");
}

#[test]
fn unknown_models_before_and_after_they_were_recorded_are_no_change() {
    let history = history(vec![
        unrecorded(1),
        sample(2, json!({RESOLVED: null, "/nodes": executed(1)})),
    ]);
    let entries = document(&history);
    let fingerprints = [0, 1].map(|index| &entries["samples"][index]["fingerprint"]);
    assert_ne!(fingerprints[0], fingerprints[1]);
    assert_eq!(changes(&history), [Json::Null, Json::Null]);
    let text = history.text();
    assert!(!text.contains('~'), "{text}");
}

#[test]
fn a_node_that_was_not_reached_is_neither_a_change_nor_a_reference() {
    let (a, b) = (Some(json!(["opus-a"])), Some(json!(["opus-b"])));
    let same = history(answered(&[a.clone(), None, a.clone()]));
    assert_eq!(changes(&same), [Json::Null, Json::Null, Json::Null]);
    let started = history(answered(&[None, a.clone()]));
    assert_eq!(changes(&started), [Json::Null, Json::Null]);

    let other = history(answered(&[a.clone(), None, b]));
    let mut changed = models_changed(known_model("opus-a"), known_model("opus-b"));
    changed["since"] = json!(id(1));
    let certain = json!({"since": id(2), "differences": [changed], "unconfirmed": []});
    assert_eq!(changes(&other), [Json::Null, Json::Null, certain]);

    // It ran, but nobody knows which model answered.
    let unknown = history(answered(&[a, Some(Json::Null)]));
    let change = &changes(&unknown)[1];
    assert_eq!(change["differences"], json!([]));
    let unconfirmed = models_changed(known_model("opus-a"), json!({"state": "unknown"}));
    assert_eq!(change["unconfirmed"], json!([unconfirmed]));
}

#[test]
fn a_new_node_is_one_change_even_if_a_later_run_is_the_first_to_reach_it() {
    let mut samples = answered(&[None, None, Some(json!(["opus-a"]))]);
    samples[0] = sample(1, json!({"/conditions/nodes": {}, "/nodes": []}));
    let changes = changes(&history(samples));
    let differences = changes[1]["differences"].as_array().assert_value();
    let model = differences
        .iter()
        .find(|changed| changed["part"] == "nodes.worker.model");
    assert_eq!(model.assert_value()["earlier"], json!({"state": "absent"}));
    assert_eq!(changes[2], Json::Null);
}

#[test]
fn a_new_node_with_an_unknown_value_is_certainly_new_only_once() {
    let unknown = json!({"state": "unknown"});
    for (field, known) in [
        ("resolvedModels", json!(["opus-a"])),
        ("harnessVersion", json!("0.156.0")),
    ] {
        let path = format!("/conditions/nodes/worker/{field}");
        let changes = changes(&history(vec![
            sample(1, json!({"/conditions/nodes": {}, "/nodes": []})),
            sample(2, json!({path.as_str(): null, "/nodes": executed(1)})),
            sample(3, json!({path.as_str(): known, "/nodes": executed(1)})),
        ]));
        let part = |earlier: Json, later: Json| json!({"part": format!("nodes.worker.{field}"), "earlier": earlier, "later": later});
        let added = changes[1]["differences"].as_array().assert_value();
        let new = part(json!({"state": "absent"}), unknown.clone());
        assert!(added.contains(&new), "{added:?}");
        let later = part(unknown.clone(), json!({"state": "known", "value": known}));
        assert_eq!(
            changes[2],
            json!({"since": id(2), "differences": [], "unconfirmed": [later]})
        );
    }
}

#[test]
fn a_node_that_is_not_reached_after_unknown_models_is_not_listed() {
    let mut samples = answered(&[Some(Json::Null), None]);
    samples.push(sample(
        3,
        json!({RESOLVED: null, "/nodes": executed(0), VERSION: "0.156.0"}),
    ));
    let changes = changes(&history(samples));
    assert_eq!(changes[1], Json::Null);
    assert_eq!(
        changes[2],
        json!({"since": id(2), "differences": [{
            "part": "nodes.worker.harnessVersion",
            "earlier": {"state": "known", "value": "0.155.0"},
            "later": {"state": "known", "value": "0.156.0"},
        }], "unconfirmed": []})
    );
}

#[test]
fn models_that_are_unknown_after_an_unreached_run_may_have_changed() {
    let history = history(answered(&[
        Some(json!(["opus-a"])),
        None,
        Some(Json::Null),
        Some(Json::Null),
    ]));
    let entries = document(&history);
    // Both are stored as `null`.
    let fingerprints = [1, 2].map(|index| &entries["samples"][index]["fingerprint"]);
    assert_eq!(fingerprints[0], fingerprints[1]);
    let mut changed = models_changed(known_model("opus-a"), json!({"state": "unknown"}));
    changed["since"] = json!(id(1));
    let possible = json!({"since": id(2), "differences": [], "unconfirmed": [changed]});
    assert_eq!(
        changes(&history),
        [Json::Null, Json::Null, possible, Json::Null]
    );
}

/// As stored before resolved models were recorded, with the fingerprint of that time.
fn unrecorded(number: u64) -> StoredSample {
    let mut earlier = sample(number, json!({RESOLVED: null, "/nodes": executed(1)}));
    earlier.sample.fingerprint = Some(serde_json::from_value(json!("f".repeat(64))).assert_value());
    earlier
}

#[test]
fn another_model_behind_the_same_name_is_a_change_and_an_unrecorded_one_may_be() {
    let history = history(vec![
        unrecorded(1),
        sample(2, json!({RESOLVED: ["opus-a"]})),
        sample(3, json!({RESOLVED: ["opus-b"]})),
    ]);
    let entries = document(&history);
    assert_eq!(entries["samples"][0]["fingerprint"], "f".repeat(64));
    let part = |earlier: Json, later: Json| json!([models_changed(earlier, later)]);
    let known = known_model;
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
        "  these may be equal or not, because a value is unknown or left to the harness\n",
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

/// The history that `bench history fix` with these filters shows of `samples`.
fn filtered(
    (experiment, tag): (Option<&str>, Option<(&str, &str)>),
    samples: Vec<StoredSample>,
) -> History {
    let arguments = BenchHistoryArgs {
        scenario: "fix".to_owned(),
        experiment: experiment.map(str::to_owned),
        tag: tag.map(|(key, value)| (key.to_owned(), value.to_owned())),
        as_text: false,
    };
    let stored = StoredSamples {
        samples,
        unreadable: Vec::new(),
    };
    History::selected(&arguments, stored).assert_value()
}

fn labelled() -> Vec<StoredSample> {
    let terse = |tags: Json| json!({"/role": "experiment", "/experiment": "terse", "/tags": tags});
    vec![
        sample(1, json!({"/tags": {"build": "1"}})),
        sample(2, terse(json!({"build": "1", "host": "ci"}))),
        sample(3, terse(json!({"build": "2"}))),
        sample(4, terse(json!({}))),
        sample(
            5,
            json!({"/role": "experiment", "/experiment": "terse prompt", "/tags": {"build": "1"}}),
        ),
        sample(6, json!({"/tags": {"build": ""}})),
        // Only an experiment sample belongs to an experiment.
        sample(7, json!({"/experiment": "terse"})),
    ]
}

fn listed(history: &History) -> Vec<&str> {
    let samples = history.samples.iter();
    samples.map(|entry| entry.id.as_str()).collect()
}

fn numbered<const N: usize>(numbers: [u64; N]) -> [String; N] {
    numbers.map(id)
}

#[test]
fn without_a_filter_every_sample_is_listed() {
    let history = filtered((None, None), labelled());
    assert_eq!(listed(&history), numbered([1, 2, 3, 4, 5, 6, 7]));
}

#[test]
fn an_experiment_selects_its_samples_by_the_exact_name() {
    let history = filtered((Some("terse"), None), labelled());
    assert_eq!(listed(&history), numbered([2, 3, 4]));
}

#[test]
fn a_tag_selects_the_samples_that_carry_exactly_this_value() {
    let history = filtered((None, Some(("build", "1"))), labelled());
    assert_eq!(listed(&history), numbered([1, 2, 5]));
    let empty = filtered((None, Some(("build", ""))), labelled());
    assert_eq!(listed(&empty), numbered([6]));
}

#[test]
fn an_experiment_and_a_tag_select_the_samples_that_match_both() {
    let history = filtered((Some("terse"), Some(("build", "1"))), labelled());
    assert_eq!(listed(&history), numbered([2]));
}

#[test]
fn changes_are_marked_between_the_listed_samples() {
    let tagged = |number: u64, version: &str, digest: char| {
        let digest = String::from(digest).repeat(64);
        let tags = json!({"build": (number % 2).to_string()});
        sample(
            number,
            json!({VERSION: version, "/scenario/digest": digest, "/tags": tags}),
        )
    };
    let samples = vec![
        tagged(1, "0.155.0", 'a'),
        tagged(2, "0.156.0", '9'),
        tagged(3, "0.155.0", 'a'),
        tagged(4, "0.156.0", '9'),
        tagged(5, "0.157.0", '8'),
    ];
    let history = filtered((None, Some(("build", "1"))), samples);
    assert_eq!(listed(&history), numbered([1, 3, 5]));
    let changed = json!({"since": id(3), "differences": [{
        "part": "nodes.worker.harnessVersion",
        "earlier": {"state": "known", "value": "0.155.0"},
        "later": {"state": "known", "value": "0.157.0"},
    }], "unconfirmed": []});
    assert_eq!(changes(&history), [Json::Null, Json::Null, changed]);
    let entries = document(&history);
    assert_eq!(entries["samples"][1]["taskChange"], Json::Null);
    assert_eq!(
        entries["samples"][2]["taskChange"],
        json!({"since": id(3), "earlier": "a".repeat(64), "later": "8".repeat(64)})
    );
}

#[test]
fn a_filter_without_a_match_names_the_command_that_lists_all_samples() {
    let filter = (Some("unknown"), None);
    let unmatched = filtered(filter, labelled());
    assert_eq!(document(&unmatched)["samples"], json!([]));
    let hint = document(&unmatched)["hint"].clone();
    let hint = hint.as_str().assert_value();
    assert!(hint.contains("no stored sample matches"), "{hint}");
    assert!(hint.contains("`zeroshot bench history fix`"), "{hint}");
    assert!(!hint.contains("bench run"), "{hint}");
    let text = unmatched.text();
    assert!(text.contains("0 samples"), "{text}");
    assert!(text.contains(hint), "{text}");

    // Another filter cannot help when nothing was measured.
    let unmeasured = filtered(filter, Vec::new());
    assert_eq!(unmeasured.hint, history(Vec::new()).hint);
}

#[test]
fn without_samples_the_command_that_makes_one_is_named() {
    let history = history(Vec::new());
    assert_eq!(document(&history)["samples"], json!([]));
    let text = history.text();
    assert!(text.contains("0 samples"), "{text}");
    assert!(text.contains("`zeroshot bench run fix`"), "{text}");
}
