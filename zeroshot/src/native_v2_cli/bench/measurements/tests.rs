use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::{Value, json};

use super::super::test_support::samples::{check, passed, sample};
use super::*;

fn readings(values: &[Option<f64>]) -> Vec<Option<Reading>> {
    values
        .iter()
        .map(|value| value.map(Reading::complete))
        .collect()
}

fn contrast(baseline: &[Option<f64>], compared: &[Option<f64>]) -> Value {
    let contrast = Contrast::of(&Sides {
        baseline: readings(baseline),
        compared: readings(compared),
    });
    serde_json::to_value(contrast).assert_value()
}

#[test]
fn unknown_values_are_no_part_of_range_median_and_difference() {
    assert_eq!(
        contrast(
            &[Some(4.0), None, Some(1.0)],
            &[Some(5.0), Some(2.0), Some(9.0)]
        ),
        json!({
            "baseline": {
                "values": [4, null, 1], "incompleteValues": [false, false, false], "known": 2,
                "range": {"minimum": 1, "maximum": 4}, "median": 2.5, "incomplete": false,
            },
            "compared": {
                "values": [5, 2, 9], "incompleteValues": [false, false, false], "known": 3,
                "range": {"minimum": 2, "maximum": 9}, "median": 5, "incomplete": false,
            },
            "difference": {"absolute": 2.5, "relativePercent": 100, "incomplete": false},
        })
    );
}

#[test]
fn a_difference_needs_known_values_and_a_relative_one_a_baseline_that_is_not_zero() {
    for (baseline, compared, absolute, relative) in [
        (Some(0.0), Some(3.0), json!(3), Value::Null),
        (Some(0.0), Some(0.0), json!(0), Value::Null),
        (Some(4.0), Some(0.0), json!(-4), json!(-100)),
        (None, Some(3.0), Value::Null, Value::Null),
        (Some(4.0), None, Value::Null, Value::Null),
        (None, None, Value::Null, Value::Null),
    ] {
        let contrast = contrast(&[baseline], &[compared]);
        assert_eq!(
            contrast["difference"],
            json!({"absolute": absolute, "relativePercent": relative, "incomplete": false}),
            "{baseline:?} {compared:?}"
        );
    }
    let unknown = contrast(&[None], &[None]);
    assert_eq!(unknown["baseline"]["median"], Value::Null);
    assert_eq!(unknown["baseline"]["range"], Value::Null);
}

#[test]
fn an_incomplete_value_marks_all_that_uses_it() {
    let known = Some(Reading::complete(2.0));
    let partly = Some(Reading {
        value: 1.0,
        incomplete: true,
    });
    let of = |baseline: Vec<_>, compared: Vec<_>| Contrast::of(&Sides { baseline, compared });
    let marked = of(vec![known, partly], vec![known]);
    assert_eq!(marked.sides.baseline.incomplete_values, [false, true]);
    assert!(marked.sides.baseline.incomplete && marked.difference.incomplete);
    assert!(!marked.sides.compared.incomplete);
    assert!(of(vec![known], vec![partly]).difference.incomplete);
    // There is no difference that could be incomplete.
    assert!(!of(vec![None], vec![partly]).difference.incomplete);
}

fn read(changes: Value) -> Value {
    let sample = sample(1, changes).sample;
    MEASUREMENTS
        .iter()
        .map(|measurement| {
            let reading = (measurement.read)(&sample);
            let value = reading.map(|reading| (Amount(reading.value), reading.incomplete));
            (measurement.name.to_owned(), json!(value))
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

#[test]
fn every_measurement_is_the_field_that_it_is_named_after() {
    let changes = json!({
        "/wallTimeMs": 1,
        "/delivery": {"remoteBranch": null, "pullRequest": null, "timeMs": 2},
        "/time": {"totalMs": 3, "agentMs": 4, "toolMs": 5, "waitingMs": 6, "outsideNodesMs": 7},
        "/tokenUsage": {"inputTokens": 8, "outputTokens": 9, "cacheReadInputTokens": 10,
            "cacheCreationInputTokens": 11, "complete": false},
        "/cost": {"usd": 0.12, "complete": false},
        "/retries": 13, "/loopIterations": 14, "/executions": 15, "/attemptRetries": 16,
        // The time and tokens of a grader are never in here.
        "/gradings": [check('a', passed())],
    });
    assert_eq!(
        read(changes),
        json!({
            "wallTimeMs": [1, false], "delivery.timeMs": [2, false],
            "time.totalMs": [3, false], "time.agentMs": [4, false], "time.toolMs": [5, false],
            "time.waitingMs": [6, false], "time.outsideNodesMs": [7, false],
            "tokenUsage.inputTokens": [8, true], "tokenUsage.outputTokens": [9, true],
            "tokenUsage.cacheReadInputTokens": [10, true],
            "tokenUsage.cacheCreationInputTokens": [11, true],
            "cost.usd": [0.12, true],
            "retries": [13, false], "loopIterations": [14, false], "executions": [15, false],
            "attemptRetries": [16, false],
        })
    );
}

#[test]
fn what_a_sample_does_not_know_is_unknown_and_not_zero() {
    let read = read(json!({
        "/time": {"totalMs": 3, "agentMs": null, "toolMs": null, "waitingMs": 0,
            "outsideNodesMs": null},
        "/tokenUsage": {"inputTokens": 0, "outputTokens": 9, "complete": true},
    }));
    let known: Vec<_> = read
        .as_object()
        .assert_value()
        .iter()
        .filter(|(_, value)| !value.is_null())
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        known,
        [
            "delivery.timeMs",
            "time.totalMs",
            "time.waitingMs",
            "tokenUsage.inputTokens",
            "tokenUsage.outputTokens",
            "wallTimeMs",
        ]
    );
}
