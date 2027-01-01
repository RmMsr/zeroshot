use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
use serde_json::{Value, json};

use super::super::test_support::samples::{
    DAY, NOW, check, executed, failed_check, id, node, not_graded, passed, review, sample,
};
use super::*;

const VERSION: &str = "/conditions/nodes/worker/harnessVersion";
const RESOLVED: &str = "/conditions/nodes/worker/resolvedModels";
const EXPERIMENT: Option<&str> = Some("terse prompt");

fn request(experiment: Option<&str>) -> Request<'_> {
    Request {
        scenario: "fix",
        digest: Sha256Digest::new("a".repeat(64)).assert_value(),
        experiment,
        window_days: 7,
        now: NOW,
    }
}

fn compare(
    request: &Request<'_>,
    samples: Vec<StoredSample>,
) -> Result<Comparison, NativeV2CliError> {
    let stored = StoredSamples {
        samples,
        unreadable: Vec::new(),
    };
    Comparison::new(request, stored)
}

/// The JSON document and the text of a comparison.
fn compared(experiment: Option<&str>, samples: Vec<StoredSample>) -> (Value, String) {
    let comparison = compare(&request(experiment), samples).assert_value();
    let document = serde_json::to_value(&comparison).assert_value();
    (document, comparison.text(&Style::default()))
}

/// The lines below the title of the last section.
fn notes_of(text: &str) -> Vec<&str> {
    let mut lines = text
        .lines()
        .skip_while(|line| !line.starts_with("── Notes "));
    assert!(lines.next().is_some(), "{text}");
    lines.collect()
}

/// Everything above the title of the last section.
fn above_notes(text: &str) -> &str {
    text.split_once("── Notes ").assert_value().0
}

fn refused(request: &Request<'_>, samples: Vec<StoredSample>) -> String {
    compare(request, samples).assert_error().to_string()
}

fn with(mut changes: Value, more: &Value) -> Value {
    let changed = changes.as_object_mut().assert_value();
    changed.extend(more.as_object().assert_value().clone());
    changes
}

fn experiment(number: u64, changes: Value) -> StoredSample {
    let labels = json!({"/role": "experiment", "/experiment": "terse prompt"});
    sample(number, with(changes, &labels))
}

fn started(number: u64, at: u64) -> StoredSample {
    sample(number, json!({"/startedAt": at}))
}

fn ids(side: &Value) -> Vec<&str> {
    let samples = side.as_array().assert_value();
    let id = |sample: &'_ Value| sample["id"].as_str().map(str::len);
    assert!(samples.iter().all(|sample| id(sample) == Some(36)));
    samples
        .iter()
        .filter_map(|sample| sample["id"].as_str())
        .collect()
}

fn assert_contains(text: &str, expected: &[&str]) {
    for expected in expected {
        assert!(text.contains(expected), "{expected:?} in {text}");
    }
}

fn measured<'a>(document: &'a Value, name: &str) -> &'a Value {
    let measurements = document["measurements"].as_array().assert_value();
    let named = |measured: &&Value| measured["measurement"] == name;
    measurements.iter().find(named).assert_value()
}

fn part<'a>(list: &'a Value, name: &str) -> Option<&'a Value> {
    let parts = list.as_array().assert_value();
    parts.iter().find(|part| part["part"] == name)
}

fn known(value: Value, samples: usize) -> Value {
    json!({"state": "known", "value": value, "samples": samples})
}

fn state(state: &str, samples: usize) -> Value {
    json!({"state": state, "samples": samples})
}

#[path = "tests/card.rs"]
mod card;
#[path = "tests/efforts.rs"]
mod efforts;

mod selecting {
    use super::*;

    #[test]
    fn the_window_includes_its_boundary() {
        let samples = || {
            vec![
                started(1, NOW - 7 * DAY - 1),
                started(2, NOW - 7 * DAY),
                started(3, NOW),
                experiment(4, json!({})),
            ]
        };
        let (document, _) = compared(EXPERIMENT, samples());
        let sides = &document["samples"];
        assert_eq!(ids(&sides["baseline"]), [id(2), id(3)]);
        assert_eq!(ids(&sides["compared"]), [id(4)]);

        for window_days in [8, u64::MAX] {
            let request = Request {
                window_days,
                ..request(EXPERIMENT)
            };
            let comparison = compare(&request, samples()).assert_value();
            assert_eq!(comparison.samples.baseline.len(), 3, "{window_days}");
        }
    }

    #[test]
    fn an_experiment_is_compared_whatever_its_age_and_is_never_baseline() {
        let old = json!({"/startedAt": NOW - 90 * DAY});
        let other = json!({"/role": "experiment", "/experiment": "terse"});
        let (document, text) = compared(
            EXPERIMENT,
            vec![experiment(1, old), sample(2, json!({})), sample(3, other)],
        );
        assert_eq!(ids(&document["samples"]["baseline"]), [id(2)]);
        assert_eq!(ids(&document["samples"]["compared"]), [id(1)]);
        let mode = json!({"kind": "experiment", "name": "terse prompt"});
        assert_eq!(document["mode"], mode);
        assert_contains(&text, &["experiment \"terse prompt\"", "last 7 days"]);
    }

    #[test]
    fn samples_of_another_task_take_no_part() {
        let other = json!({"/scenario/digest": "9".repeat(64)});
        let (document, _) = compared(
            EXPERIMENT,
            vec![
                sample(1, other.clone()),
                sample(2, json!({})),
                experiment(3, other),
                experiment(4, json!({})),
            ],
        );
        assert_eq!(ids(&document["samples"]["baseline"]), [id(2)]);
        assert_eq!(ids(&document["samples"]["compared"]), [id(4)]);
    }

    #[test]
    fn drift_is_the_newest_baseline_sample_beside_those_before_it() {
        let (document, text) = compared(
            None,
            vec![
                started(1, NOW - 8 * DAY),
                started(2, NOW - 3 * DAY),
                started(3, NOW - 2 * DAY),
                started(4, NOW - DAY),
                experiment(5, json!({})),
            ],
        );
        assert_eq!(ids(&document["samples"]["baseline"]), [id(2), id(3)]);
        assert_eq!(ids(&document["samples"]["compared"]), [id(4)]);
        assert_eq!(document["mode"], json!({"kind": "drift"}));
        assert_contains(
            &text,
            &[
                "○ BASELINE  earlier baselines, last 7 days · 2 samples, 2 succeeded\n",
                "● COMPARED  newest baseline sample · 1 sample, 1 succeeded\n",
                "\nWarning: the compared side has only 1 sample;",
            ],
        );
    }

    #[test]
    fn a_stale_baseline_is_not_compared_but_can_be_renewed_or_widened() {
        let old = || vec![started(1, NOW - 30 * DAY), started(2, NOW - 20 * DAY)];
        let with_experiment = [old(), vec![experiment(3, json!({}))]].concat();
        let problem = refused(&request(EXPERIMENT), with_experiment.clone());
        assert_contains(
            &problem,
            &[
                "stale",
                "the last 7 days",
                "2026-12-08 10:00:00 UTC",
                "`zeroshot bench run fix`",
                "`--window 21`",
            ],
        );
        // Drift needs two of them.
        assert_contains(&refused(&request(None), old()), &["`--window 31`"]);
        for (experiment, window_days) in [(EXPERIMENT, 21), (None, 31)] {
            let request = Request {
                window_days,
                ..request(experiment)
            };
            assert!(compare(&request, with_experiment.clone()).is_ok());
        }

        // A longer window is offered only when it holds enough samples.
        let only = started(2, NOW - 20 * DAY);
        let problem = refused(&request(None), vec![only.clone()]);
        assert_contains(
            &problem,
            &[
                "stale",
                "2026-12-08 10:00:00 UTC",
                "only older one",
                "drift needs two baseline samples",
                "`zeroshot bench run fix`",
            ],
        );
        assert!(!problem.contains("--window"), "{problem}");
        let problem = refused(&request(EXPERIMENT), vec![only, experiment(3, json!({}))]);
        assert_contains(&problem, &["stale", "`--window 21`"]);
    }

    #[test]
    fn a_baseline_that_never_existed_has_no_wider_window() {
        let changed = json!({"/scenario/digest": "9".repeat(64)});
        for (samples, reason) in [
            (vec![experiment(1, json!({}))], "no older one"),
            (
                vec![sample(2, changed), experiment(1, json!({}))],
                "1 stored baseline sample solved another task",
            ),
        ] {
            let problem = refused(&request(EXPERIMENT), samples);
            assert_contains(&problem, &["stale", reason, "`zeroshot bench run fix`"]);
            assert!(!problem.contains("--window"), "{problem}");
        }
    }

    #[test]
    fn one_baseline_sample_shows_no_drift() {
        let only = started(2, NOW - DAY);
        let problem = refused(&request(None), vec![only.clone()]);
        let expected = ["no earlier baseline", "`zeroshot bench run fix`"];
        assert_contains(&problem, &expected);
        assert!(!problem.contains("--window"), "{problem}");

        let problem = refused(&request(None), vec![started(1, NOW - 9 * DAY), only]);
        assert_contains(&problem, &expected);
        assert_contains(&problem, &["`--window 10`"]);
    }

    #[test]
    fn an_experiment_without_samples_is_explained() {
        let named = |number, name: &str| {
            sample(number, json!({"/role": "experiment", "/experiment": name}))
        };
        let unknown = Some("it's new");
        let problem = refused(&request(unknown), vec![sample(1, json!({}))]);
        assert_contains(&problem, &["no sample", "no experiments yet"]);
        assert_contains(&problem, &["`zeroshot bench run fix --experiment "]);
        #[cfg(not(windows))]
        assert_contains(&problem, &[r"--experiment 'it'\''s new'`"]);

        let samples = vec![named(1, "b\u{1b}"), named(2, "a"), named(3, "a")];
        let problem = refused(&request(unknown), samples);
        assert_contains(
            &problem,
            &["experiments of the scenario are \"a\", \"b\\u{1b}\";"],
        );

        let earlier = json!({"/scenario/digest": "9".repeat(64)});
        let problem = refused(&request(EXPERIMENT), vec![experiment(1, earlier)]);
        assert_contains(
            &problem,
            &["only 1 sample of an earlier version of the task"],
        );
    }

    #[test]
    fn a_refusal_mentions_records_that_were_skipped() {
        let state = openengine_cluster_testkit::TemporaryDirectory::for_test("bench-compare");
        let folder = state.as_path().join("benchmarks/fix").join(id(1));
        std::fs::create_dir_all(&folder).assert_value();
        std::fs::write(folder.join("sample.json"), "{").assert_value();
        let stored = StoredSamples::read(state.as_path(), "fix").assert_value();
        let problem = Comparison::new(&request(None), stored).assert_error();
        assert_contains(
            &problem.to_string(),
            &["1 stored record", "`zeroshot bench history fix`"],
        );
    }
}

mod measuring {
    use super::*;

    #[test]
    fn medians_are_compared_and_only_the_document_has_every_value() {
        let took = |millis: u64| json!({"/wallTimeMs": millis});
        let (document, text) = compared(
            EXPERIMENT,
            vec![
                sample(1, took(100_000)),
                sample(2, took(300_000)),
                experiment(3, took(100_000)),
            ],
        );
        let wall_time = measured(&document, "wallTimeMs");
        assert_eq!(wall_time["unit"], "milliseconds");
        assert_eq!(wall_time["baseline"]["values"], json!([100_000, 300_000]));
        assert_eq!(wall_time["baseline"]["median"], 200_000);
        assert_eq!(
            wall_time["difference"],
            json!({"absolute": -100_000, "relativePercent": -50, "incomplete": false})
        );
        // Zero is a known value, but nothing is relative to it.
        assert_eq!(
            measured(&document, "delivery.timeMs")["difference"],
            json!({"absolute": 0, "relativePercent": null, "incomplete": false})
        );
        assert_eq!(measured(&document, "cost.usd")["baseline"]["known"], 0);
        assert_contains(
            &text,
            &[
                "\nDifferences are the median of the compared side minus the median of the baseline.\n",
                "  1m 40s - 5m 00s\n",
                "-1m 40s",
                "  -50.0%\n",
                "\nUnknown on both sides: time.totalMs,",
            ],
        );
        assert!(!text.contains("1m 40s, 5m 00s"), "{text}");
    }

    #[test]
    fn incomplete_and_unknown_values_are_marked() {
        let used = |tokens: u64, complete: bool| {
            json!({"/tokenUsage":
                {"inputTokens": tokens, "outputTokens": 1, "complete": complete}})
        };
        let (document, text) = compared(
            EXPERIMENT,
            vec![
                sample(1, used(4_000, true)),
                sample(2, used(1_000, false)),
                sample(3, json!({})),
                experiment(4, used(5_000, true)),
            ],
        );
        let input = measured(&document, "tokenUsage.inputTokens");
        assert_eq!(input["baseline"]["values"], json!([4_000, 1_000, null]));
        assert_eq!(
            input["baseline"]["incompleteValues"],
            json!([false, true, false])
        );
        assert_eq!(input["baseline"]["incomplete"], true);
        assert_eq!(input["compared"]["incomplete"], false);
        assert_eq!(input["difference"]["incomplete"], true);
        assert_contains(
            &text,
            &[
                "         2,500*",
                "  1,000 - 4,000*  2 of 3 known\n",
                "        +2,500*",
                "  +100.0%\n",
                "\n* incomplete",
            ],
        );
    }

    #[test]
    fn failed_runs_stay_in_and_are_pointed_out() {
        let failed = json!({"/outcome": {"status": "failed", "reason": "too\u{1b} long"}});
        let (document, text) = compared(
            EXPERIMENT,
            vec![
                sample(1, json!({})),
                sample(2, failed.clone()),
                experiment(3, failed),
            ],
        );
        let outcome = &document["outcome"];
        assert_eq!(
            outcome["baseline"],
            json!({"succeeded": 1, "samples": 2, "successPercent": 50,
                "failures": [{"reason": "too\u{1b} long", "samples": 1}]})
        );
        assert_eq!(outcome["differencePercentagePoints"], -50);
        assert_eq!(
            measured(&document, "wallTimeMs")["compared"]["values"],
            json!([1078])
        );
        assert_eq!(document["notes"].as_array().assert_value().len(), 3);
        assert_contains(
            &text,
            &[
                "2 samples, 1 succeeded, 1 failed\n",
                "1 sample, 0 succeeded, 1 failed\n",
                "  failed: too\\u{1b} long\n",
                "\nthe baseline contains 1 failed run,",
                "\nthe compared side contains 1 failed run,",
            ],
        );
        assert!(!text.contains('\u{1b}'), "{text:?}");
    }

    #[test]
    fn few_samples_give_a_warning_for_their_side_only() {
        for (baseline, compared_side, warned) in [
            (3, 3, &[][..]),
            (2, 3, &["the baseline has only 2 samples"]),
            (3, 1, &["the compared side has only 1 sample;"]),
            (1, 2, &["the baseline has", "the compared side has"]),
        ] {
            let samples = (1..=baseline)
                .map(|number| sample(number, json!({})))
                .chain((1..=compared_side).map(|number| experiment(10 + number, json!({}))))
                .collect();
            let (document, text) = compared(EXPERIMENT, samples);
            let warnings = document["warnings"].as_array().assert_value();
            assert_eq!(warnings.len(), warned.len(), "{warnings:?}");
            let warnings = notes_of(&text);
            let warnings = warnings.iter().filter(|note| note.starts_with("Warning: "));
            assert_eq!(warnings.count(), warned.len(), "{text}");
            assert!(!above_notes(&text).contains("Warning"), "{text}");
            assert_contains(&text, warned);
        }
    }
}

mod starting_conditions {
    use super::*;

    #[test]
    fn equal_conditions_are_stated_as_such() {
        let samples = vec![sample(1, json!({})), experiment(2, json!({}))];
        let (document, text) = compared(EXPERIMENT, samples);
        assert_eq!(
            document["conditions"],
            json!({"differences": [], "unconfirmed": [],
                "unknownSamples": {"baseline": [], "compared": []}})
        );
        assert_contains(&text, &["nothing differs"]);
    }

    #[test]
    fn a_mixed_baseline_is_shown_with_the_number_of_each_value() {
        let (document, text) = compared(
            EXPERIMENT,
            vec![
                sample(1, json!({})),
                sample(2, json!({VERSION: "0.156.0"})),
                sample(3, json!({})),
                experiment(4, json!({VERSION: "0.156.0"})),
            ],
        );
        let differences = &document["conditions"]["differences"];
        assert_eq!(
            *differences,
            json!([{
                "part": "nodes.worker.harnessVersion",
                "inFingerprint": true,
                "baseline": [known(json!("0.155.0"), 2), known(json!("0.156.0"), 1)],
                "compared": [known(json!("0.156.0"), 1)],
            }])
        );
        assert_contains(&text, &["  0.155.0 (2 of 3), 0.156.0 (1 of 3)  0.156.0\n"]);
    }

    #[test]
    fn another_model_behind_the_same_name_is_a_difference() {
        let one = sample(1, json!({RESOLVED: ["opus-a"]}));
        let changed = experiment(2, json!({RESOLVED: ["opus-a", "opus-b"]}));
        assert_ne!(one.sample.fingerprint, changed.sample.fingerprint);
        let (document, text) = compared(EXPERIMENT, vec![one.clone(), changed]);
        assert_eq!(
            document["conditions"]["differences"],
            json!([{
                "part": "nodes.worker.resolvedModels",
                "inFingerprint": true,
                "baseline": [known(json!(["opus-a"]), 1)],
                "compared": [known(json!(["opus-a", "opus-b"]), 1)],
            }])
        );
        assert_contains(
            &text,
            &["\nnodes.worker.resolvedModels           opus-a              opus-a + opus-b\n"],
        );

        // Unknown may be the same model, and so may two samples of which neither knows it.
        for baseline in [one, sample(1, json!({RESOLVED: null}))] {
            let unknown = experiment(2, json!({RESOLVED: null}));
            let (document, text) = compared(EXPERIMENT, vec![baseline, unknown]);
            let conditions = &document["conditions"];
            assert_eq!(conditions["differences"], json!([]));
            let part = part(&conditions["unconfirmed"], "nodes.worker.resolvedModels");
            assert_eq!(
                part.assert_value()["compared"],
                json!([state("unknown", 1)])
            );
            assert!(!text.contains("nothing differs"), "{text}");
            assert!(!above_notes(&text).contains("resolvedModels"), "{text}");
            assert_contains(&text, &["value is unknown: nodes.worker.resolvedModels\n"]);
        }
    }

    #[test]
    fn a_node_that_was_not_reached_is_no_difference() {
        const PART: &str = "nodes.worker.resolvedModels";
        let answered = |models: Value| json!({RESOLVED: models, "/nodes": executed(1)});
        let unreached = || json!({RESOLVED: null, "/nodes": executed(0)});
        let samples = vec![
            sample(1, answered(json!(["opus-a"]))),
            experiment(2, unreached()),
        ];
        assert_ne!(samples[0].sample.fingerprint, samples[1].sample.fingerprint);
        let (document, _) = compared(EXPERIMENT, samples);
        for list in ["differences", "unconfirmed"] {
            assert_eq!(document["conditions"][list], json!([]), "{list}");
        }

        // It ran, but nobody knows which model answered.
        let samples = vec![
            sample(1, answered(json!(["opus-a"]))),
            experiment(2, answered(Value::Null)),
        ];
        let (document, _) = compared(EXPERIMENT, samples);
        assert_eq!(document["conditions"]["differences"], json!([]));
        assert!(part(&document["conditions"]["unconfirmed"], PART).is_some());

        // Other samples do differ.
        let samples = vec![
            sample(1, answered(json!(["opus-a"]))),
            sample(2, unreached()),
            experiment(3, answered(json!(["opus-b"]))),
        ];
        let (document, text) = compared(EXPERIMENT, samples);
        let difference = part(&document["conditions"]["differences"], PART).assert_value();
        assert_eq!(
            difference["baseline"],
            json!([known(json!(["opus-a"]), 1), state("not_reached", 1)])
        );
        assert_contains(&text, &["opus-a (1 of 2), not reached (1 of 2)  opus-b\n"]);
    }

    #[test]
    fn a_missing_node_differs_and_an_unknown_value_is_unconfirmed() {
        let node = json!({"harness": "codex", "harnessVersion": null, "provider": "openai",
            "model": "m", "effort": null});
        let (document, text) = compared(
            EXPERIMENT,
            vec![
                sample(1, json!({VERSION: null})),
                experiment(2, json!({"/conditions/nodes/second": node})),
            ],
        );
        let conditions = &document["conditions"];
        let second = part(&conditions["differences"], "nodes.second.harnessVersion");
        let second = second.assert_value();
        assert_eq!(second["baseline"], json!([state("absent", 1)]));
        assert_eq!(second["compared"], json!([state("unknown", 1)]));
        assert_eq!(
            conditions["unconfirmed"],
            json!([{
                "part": "nodes.worker.harnessVersion",
                "inFingerprint": true,
                "baseline": [state("unknown", 1)],
                "compared": [known(json!("0.155.0"), 1)],
            }])
        );
        assert_contains(&text, &["not present"]);
        // The effort of the second node is a difference, so nothing here is left to the harness.
        assert_eq!(
            notes_of(&text).last(),
            Some(
                &"Cannot be confirmed as equal, because a value is unknown: \
                 nodes.worker.harnessVersion"
            )
        );
        assert!(!above_notes(&text).contains("nodes.worker.harnessVersion"));
    }

    #[test]
    fn tags_and_the_host_are_compared_outside_the_fingerprint() {
        let (document, text) = compared(
            EXPERIMENT,
            vec![
                sample(1, json!({"/tags": {"build": "1\u{1b}"}, "/host/cores": 4})),
                experiment(2, json!({"/host/cpuModel": null})),
            ],
        );
        let conditions = &document["conditions"];
        let expected = |part: &str, baseline: Value, compared: Value| {
            json!({"part": part, "inFingerprint": false,
                "baseline": [baseline], "compared": [compared]})
        };
        assert_eq!(
            conditions["differences"],
            json!([
                expected("tags.build", known(json!("1\u{1b}"), 1), state("absent", 1)),
                expected("host.cores", known(json!(4), 1), known(json!(8), 1)),
            ])
        );
        assert_eq!(
            conditions["unconfirmed"],
            json!([expected(
                "host.cpuModel",
                known(json!("Fast"), 1),
                state("unknown", 1)
            )])
        );
        assert_contains(
            &text,
            &[
                "\ntags.build                            1\\u{1b}             not present\n\
                 host.cores                            4                   8\n",
                "because a value is unknown: host.cpuModel\n",
            ],
        );
    }

    #[test]
    fn samples_of_earlier_versions_are_unknown_and_not_different() {
        for conditions in [Value::Null, json!({"delivery": "local"})] {
            let earlier = json!({"/conditions": conditions, "/host": null});
            let samples = vec![
                sample(1, earlier),
                sample(2, json!({})),
                experiment(3, json!({VERSION: "0.156.0"})),
            ];
            let (document, text) = compared(EXPERIMENT, samples.clone());
            let found = &document["conditions"];
            assert_eq!(
                found["unknownSamples"],
                json!({"baseline": [id(1)], "compared": []})
            );
            let version = part(&found["differences"], "nodes.worker.harnessVersion");
            assert_eq!(
                version.assert_value()["baseline"],
                json!([state("unknown", 1), known(json!("0.155.0"), 1)])
            );
            assert_eq!(found["differences"].as_array().assert_value().len(), 1);
            let host = part(&found["unconfirmed"], "host.operatingSystem.name");
            assert_eq!(
                host.assert_value()["baseline"],
                json!([state("unknown", 1), known(json!("Linux"), 1)])
            );
            let unknown = format!("Conditions unknown for 1 sample of the baseline: {}", id(1));
            assert!(notes_of(&text).contains(&unknown.as_str()), "{text}");

            // Without any known side, nothing may read as equal.
            let samples = vec![samples[0].clone(), experiment(3, json!({}))];
            let (_, text) = compared(EXPERIMENT, samples);
            assert_contains(&text, &["no known difference", &unknown]);
            assert!(!text.contains("nothing differs"), "{text}");
        }
    }
}

mod grading {
    use super::*;

    fn graded(gradings: Value) -> Value {
        json!({ "/gradings": gradings })
    }

    #[test]
    fn without_gradings_there_is_no_section() {
        let samples = vec![sample(1, json!({})), experiment(2, json!({}))];
        let (document, text) = compared(EXPERIMENT, samples);
        assert_eq!(document.get("gradings"), None);
        assert!(!text.contains("Gradings"), "{text}");
    }

    #[test]
    fn every_sample_counts_once_in_the_share_of_passed_checks() {
        let (document, text) = compared(
            EXPERIMENT,
            vec![
                sample(1, graded(json!([check('b', passed())]))),
                sample(
                    2,
                    graded(json!([
                        check('b', passed()),
                        check('b', not_graded()),
                        check('b', failed_check()),
                    ])),
                ),
                experiment(3, graded(json!([check('b', failed_check())]))),
            ],
        );
        let gradings = &document["gradings"];
        let group = &gradings["groups"][0];
        assert_eq!(
            group["passed"],
            json!({
                "baseline": {"percentValues": [100, 50], "meanPercent": 75},
                "compared": {"percentValues": [0], "meanPercent": 0},
                "differencePercentagePoints": -75,
            })
        );
        assert_eq!(group["command"], json!(["npm", "test"]));
        assert_eq!(group["fingerprint"], "b".repeat(64));
        assert_eq!(group["unknownParts"], json!([]));
        assert_eq!(group["unconfirmedEfforts"], json!([]));
        let results = &group["samples"]["baseline"][1]["results"];
        assert_eq!(results.as_array().assert_value().len(), 2, "{results}");
        assert_eq!(group["warnings"].as_array().assert_value().len(), 2);
        assert_eq!(gradings["hint"], Value::Null);
        assert_contains(
            &text,
            &[
                "\ncheck bbbbbbbbbbbb  [\"npm\", \"test\"]\n\
                 \x20 passed            mean  per sample\n\
                 \x20 baseline         75.0%  100.0%, 50.0%\n\
                 \x20 compared          0.0%  0.0%\n\
                 \x20 delta            -75.0 percentage points\n\
                 results\n",
                "passed; failed with exit code 1\n",
                "\nWarning: check bbbbbbbbbbbb: the baseline of this grader has only 2 samples",
            ],
        );
    }

    #[test]
    fn findings_are_compared_by_the_median_of_each_sample() {
        let (document, text) = compared(
            EXPERIMENT,
            vec![
                sample(
                    1,
                    graded(json!([review('c', [1, 0, 2]), review('c', [4, 0, 2])])),
                ),
                sample(2, graded(json!([review('c', [0, 0, 6])]))),
                experiment(3, graded(json!([review('c', [5, 1, 2])]))),
            ],
        );
        let group = &document["gradings"]["groups"][0];
        let findings = &group["findings"];
        assert_eq!(findings["high"]["baseline"]["values"], json!([2.5, 0]));
        assert_eq!(findings["high"]["baseline"]["median"], 1.25);
        assert_eq!(
            findings["high"]["difference"],
            json!({"absolute": 3.75, "relativePercent": 300, "incomplete": false})
        );
        assert_eq!(
            findings["medium"]["difference"],
            json!({"absolute": 1, "relativePercent": null, "incomplete": false})
        );
        assert_eq!(findings["low"]["difference"]["absolute"], -2);
        // The effort is not set, but everything that decides the default of the harness is known.
        assert_eq!(group["unknownParts"], json!([]));
        assert_eq!(group["unconfirmedEfforts"], json!([]));
        assert!(!text.contains("confirmed"), "{text}");
        assert_contains(
            &text,
            &[
                "\nreview cccccccccccc  ",
                "  1 high, 0 medium, 2 low; 4 high, 0 medium, 2 low\n",
            ],
        );
    }

    #[test]
    fn other_configurations_and_samples_without_a_result_are_only_named() {
        let (document, text) = compared(
            EXPERIMENT,
            vec![
                sample(
                    1,
                    graded(json!([check('b', passed()), check('d', passed())])),
                ),
                sample(2, json!({})),
                sample(3, graded(json!([check('e', not_graded())]))),
                experiment(
                    4,
                    graded(json!([check('b', passed()), check('e', passed())])),
                ),
            ],
        );
        let gradings = &document["gradings"];
        assert_eq!(gradings["groups"].as_array().assert_value().len(), 1);
        let left_out: Vec<_> = gradings["notCompared"]
            .as_array()
            .assert_value()
            .iter()
            .map(|configuration| {
                let sides = &configuration["samples"];
                let sides = [ids(&sides["baseline"]), ids(&sides["compared"])];
                (configuration["fingerprint"].clone(), sides.concat())
            })
            .collect();
        let (first, last) = (id(1), id(4));
        assert_eq!(
            left_out,
            [
                (json!("d".repeat(64)), vec![first.as_str()]),
                (json!("e".repeat(64)), vec![last.as_str()]),
            ]
        );
        assert_eq!(
            gradings["samplesWithoutResult"],
            json!({"baseline": [id(2), id(3)], "compared": []})
        );
        assert_contains(
            &text,
            &[
                "only one side has results: check dddddddddddd",
                "\nGradings are not compared for 2 samples of the baseline without a grading result: ",
                "\n`zeroshot bench grade SAMPLE --like OTHER-SAMPLE`",
            ],
        );
        assert!(!above_notes(&text).contains("without a grading result"));
    }
}
