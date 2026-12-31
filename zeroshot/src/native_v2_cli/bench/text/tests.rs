use openengine_cluster_testkit::assertions::AssertValue as _;
use serde_json::json;

use super::*;

#[test]
fn control_and_reordering_characters_are_escaped() {
    let stored = "a\u{1b}[31m\n\t\u{7f}\u{9b}\u{202e}b \"\\é";
    let shown = escape(stored);
    assert_eq!(shown, "a\\u{1b}[31m\\n\\t\\u{7f}\\u{9b}\\u{202e}b \"\\é");
    assert_eq!(quoted("x\ny"), "\"x\\ny\"");
    let failed = Outcome::Failed {
        reason: "bad\u{7}".to_owned(),
    };
    assert_eq!(outcome(&failed), "failed: bad\\u{7}");
    assert_eq!(part_value(&PartValue::Known(json!("\u{1b}c"))), "\\u{1b}c");
    assert_eq!(
        part_value(&PartValue::Known(json!(["\u{9b}", "b"]))),
        "\\u{9b} + b"
    );
}

#[test]
fn amounts_are_readable() {
    for (unit, value, expected) in [
        (Unit::Milliseconds, 0.0, "0ms"),
        (Unit::Milliseconds, 999.4, "999ms"),
        (Unit::Milliseconds, 1_000.0, "1.0s"),
        (Unit::Milliseconds, 59_949.0, "59.9s"),
        (Unit::Milliseconds, 59_950.0, "1m 00s"),
        (Unit::Milliseconds, 905_000.0, "15m 05s"),
        (Unit::Milliseconds, 3_599_500.0, "1h 00m 00s"),
        (Unit::Milliseconds, 93_784_000.0, "26h 03m 04s"),
        (Unit::Tokens, 0.0, "0"),
        (Unit::Tokens, 999.0, "999"),
        (Unit::Tokens, 1_000.0, "1,000"),
        (Unit::Tokens, 1_234_567.5, "1,234,567.5"),
        (Unit::Count, 1.5, "1.5"),
        (Unit::Usd, 0.0, "$0.0000"),
        (Unit::Usd, 0.000_000_007, "<$0.0001"),
        (Unit::Usd, 0.0123, "$0.0123"),
        (Unit::Usd, 1_234.567, "$1,234.57"),
    ] {
        assert_eq!(amount(unit, value), expected, "{unit:?} {value}");
    }
    let tokens = |value| signed(value, |value| amount(Unit::Tokens, value));
    assert_eq!(
        [tokens(-1_500.0), tokens(0.0), tokens(2.0)],
        ["-1,500", "0", "+2"]
    );
    assert_eq!(signed(-20.44, percent), "-20.4%");
    assert_eq!(signed(1_519.04, percent), "+1,519.0%");
}

#[test]
fn a_difference_is_not_more_exact_than_the_medians_that_it_belongs_to() {
    let long = [393_000.0, 390_000.0];
    for (value, medians, expected) in [
        (3_000.0, long, "3s"),
        (2_600.0, long, "3s"),
        (59_700.0, long, "1m 00s"),
        (291_000.0, long, "4m 51s"),
        (400.0, long, "400ms"),
        (3_000.0, [62_000.0, 59_000.0], "3.0s"),
    ] {
        let shown = difference(Unit::Milliseconds, value, medians);
        assert_eq!(shown, expected, "{value} {medians:?}");
    }
    assert_eq!(difference(Unit::Tokens, 3_000.0, long), "3,000");
}

#[test]
fn times_are_written_in_utc() {
    let at = |millis| time(UnixTimestampMillis::new(millis).assert_value());
    assert_eq!(at(1_798_452_005_999), "2026-12-28 10:00:05 UTC");
    let to_the_minute = UnixTimestampMillis::new(1_798_452_059_999).assert_value();
    assert_eq!(minute(to_the_minute), "2026-12-28 10:00 UTC");
    assert_eq!(at(1), "1970-01-01 00:00:00 UTC");
    let far = 9_007_199_254_740_991;
    assert_eq!(at(far), format!("{far} ms since 1970"));
}

#[test]
fn digests_are_shortened_and_other_values_are_not() {
    let known = |text: &str| part_value(&PartValue::Known(json!(text)));
    assert_eq!(known(&"a1".repeat(32)), "a1a1a1a1a1a1");
    assert_eq!(known(&"xy".repeat(32)), "xy".repeat(32));
    assert_eq!(known(""), "\"\"");
    assert_eq!(part_value(&PartValue::Known(json!(8))), "8");
    // Lists of values are joined by commas, so the models of one sample must not be.
    let models = PartValue::Known(json!(["opus-a", "opus-b"]));
    assert_eq!(part_value(&models), "opus-a + opus-b");
    assert_eq!(part_value(&PartValue::Unknown), "unknown");
    assert_eq!(part_value(&PartValue::Absent), "not present");
    assert_eq!(part_value(&PartValue::NotReached), "not reached");
}

#[test]
fn columns_are_aligned_by_their_width_on_the_terminal() {
    let row = |cells: [&str; 2]| cells.map(str::to_owned).to_vec();
    let rows = [row(["日本", "x"]), row(["a", "y"]), row(["b", ""])];
    assert_eq!(table(2, &rows), "  日本  x\n  a     y\n  b\n");
}
