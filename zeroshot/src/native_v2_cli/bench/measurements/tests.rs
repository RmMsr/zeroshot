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
                "range": {"minimum": 1, "maximum": 4},
                "majorityRange": {"minimum": 1, "maximum": 4}, "median": 2.5, "incomplete": false,
            },
            "compared": {
                "values": [5, 2, 9], "incompleteValues": [false, false, false], "known": 3,
                "range": {"minimum": 2, "maximum": 9},
                "majorityRange": {"minimum": 2, "maximum": 9}, "median": 5, "incomplete": false,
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
    let baseline = unknown["baseline"].as_object().assert_value();
    assert_eq!(baseline.get("majorityRange"), Some(&Value::Null));
}

fn statistics(values: &[f64]) -> Statistics {
    let values: Vec<_> = values.iter().map(|value| Some(*value)).collect();
    Statistics::of(&readings(&values))
}

/// The majority range of values in any order.
fn majority(values: &[f64]) -> [f64; 2] {
    let range = statistics(values).majority_range.assert_value();
    [range.minimum.0, range.maximum.0]
}

#[test]
fn the_majority_range_is_the_shortest_one_with_three_quarters_of_the_values() {
    for (values, expected) in [
        (&[7.0][..], [7.0, 7.0]),
        (&[1.0, 100.0], [1.0, 100.0]),
        (&[1.0, 2.0, 100.0], [1.0, 100.0]),
        // An outlier at either end is outside, while range and median still use it.
        (&[100.0, 10.0, 12.0, 11.0], [10.0, 12.0]),
        (&[1.0, 98.0, 100.0, 99.0], [98.0, 100.0]),
        // 4 of 5, and 6 of 8.
        (&[1.0, 2.0, 3.0, 4.0, 9.0], [1.0, 4.0]),
        (&[0.0, 6.0, 7.0, 8.0, 9.0], [6.0, 9.0]),
        (&[1.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 30.0], [5.0, 10.0]),
        (&[3.0, 3.0, 3.0, 3.0], [3.0, 3.0]),
    ] {
        assert_eq!(majority(values), expected, "{values:?}");
    }
    let outlier = statistics(&[100.0, 10.0, 12.0, 11.0]);
    assert_eq!(outlier.median, Some(Amount(11.5)));
    assert_eq!(outlier.range.assert_value().maximum, Amount(100.0));
}

#[test]
fn equally_short_majority_ranges_are_told_apart_by_their_centre_and_then_the_lower_one_counts() {
    // 0 to 10 and 4 to 14: the median is 9, and the centres are 5 and 9.
    assert_eq!(majority(&[0.0, 4.0, 9.0, 10.0, 14.0]), [4.0, 14.0]);
    // Mirrored, it is the lower one.
    assert_eq!(majority(&[0.0, 4.0, 5.0, 10.0, 14.0]), [0.0, 10.0]);
    assert_eq!(majority(&[1.0, 2.0, 3.0, 4.0]), [1.0, 3.0]);
    // Costs are not exact: 0.3 - 0.1 is more than 0.4 - 0.2 by the last digit.
    for start in [0.1, 0.7, 1.1, 3.3] {
        let values = [0.0, 0.1, 0.2, 0.3].map(|step| start + step);
        assert_eq!(majority(&values), [values[0], values[2]], "{start}");
    }
}

#[test]
fn unknown_values_do_not_count_for_the_majority_range() {
    let values = [Some(100.0), None, Some(10.0), None, Some(12.0), Some(11.0)];
    let contrast = contrast(&values, &[None]);
    assert_eq!(
        contrast["baseline"]["majorityRange"],
        json!({"minimum": 10, "maximum": 12})
    );
    assert_eq!(contrast["compared"]["majorityRange"], Value::Null);
}

#[test]
fn two_groups_need_a_gap_of_more_than_half_the_range_and_two_values_on_each_side() {
    let noted = |baseline: &[f64], compared: &[f64]| {
        let sides = Sides {
            baseline: statistics(baseline),
            compared: statistics(compared),
        };
        two_groups(("wallTimeMs", Unit::Milliseconds), &sides)
    };
    let two = [234_000.0, 820_000.0, 238_000.0, 824_000.0];
    let one = [1.0, 2.0, 3.0];
    let text = "has two groups, 2 samples near 3m 56s and 2 near 13m 42s";
    assert_eq!(noted(&two, &one), [format!("wallTimeMs: baseline {text}")]);
    assert_eq!(noted(&one, &two), [format!("wallTimeMs: compared {text}")]);
    assert_eq!(noted(&two, &two).len(), 2);
    for values in [
        // The gap is exactly half of the range.
        &[0.0, 25.0, 75.0, 100.0][..],
        // Costs are not exact: both of these gaps are more than half by the last digit.
        &[0.0, 0.1, 0.4, 0.6],
        &[0.5, 0.6, 0.8, 0.9],
        // Only one value is on one side of it.
        &[0.0, 1.0, 2.0, 100.0],
        &[0.0, 98.0, 99.0, 100.0],
        &[0.0, 100.0],
        &[5.0, 5.0, 5.0, 5.0],
        &[],
    ] {
        assert_eq!(noted(values, &one), [""; 0], "{values:?}");
    }
    assert_eq!(noted(&[0.0, 24.0, 75.0, 100.0], &one).len(), 1);
}

fn incomplete(value: f64) -> Option<Reading> {
    Some(Reading {
        value,
        incomplete: true,
    })
}

mod groups_with_incomplete_values {
    use super::*;

    /// The note must name these two medians.
    fn assert_noted(baseline: &[Option<Reading>], lower: &str, upper: &str) {
        let sides = Sides {
            baseline: Statistics::of(baseline),
            compared: statistics(&[1.0]),
        };
        assert_eq!(
            two_groups(("tokenUsage.inputTokens", Unit::Tokens), &sides),
            [format!(
                "tokenUsage.inputTokens: baseline has two groups, 2 samples near {lower} and 2 near \
                 {upper}"
            )]
        );
    }

    fn complete(value: f64) -> Option<Reading> {
        Some(Reading::complete(value))
    }

    #[test]
    fn the_lower_one_is_marked() {
        let lower = [incomplete(100_000.0), incomplete(102_000.0)];
        let upper = [complete(330_000.0), complete(332_000.0)];
        assert_noted(&[lower, upper].concat(), "101,000*", "331,000");
    }

    #[test]
    fn the_upper_one_is_marked() {
        let lower = [complete(100_000.0), complete(102_000.0)];
        let upper = [incomplete(330_000.0), incomplete(332_000.0)];
        assert_noted(&[lower, upper].concat(), "101,000", "331,000*");
    }

    #[test]
    fn one_such_value_is_enough() {
        let lower = [complete(100_000.0), incomplete(102_000.0)];
        let upper = [complete(330_000.0), complete(332_000.0)];
        assert_noted(&[lower, upper].concat(), "101,000*", "331,000");
    }

    #[test]
    fn the_mark_stays_with_its_value_in_any_order_and_beside_unknown_ones() {
        let baseline = [
            complete(332_000.0),
            None,
            complete(100_000.0),
            incomplete(330_000.0),
            complete(102_000.0),
        ];
        assert_noted(&baseline, "101,000", "331,000*");
    }
}

#[test]
fn an_incomplete_value_marks_all_that_uses_it() {
    let known = Some(Reading::complete(2.0));
    let partly = incomplete(1.0);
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
