//! The layout of the card, mostly as whole lines, so that every column is checked.
use super::*;

/// The scale has the same 49 columns in every layout.
const GRAPH: usize = 26;
const CELLS: usize = 49;
const HALF: usize = 24;

const SECOND: u64 = 1_000;
const HOUR: u64 = 3_600 * SECOND;

/// One sample for each value of each side.
fn sides(baseline: Vec<Value>, compared: Vec<Value>) -> Vec<StoredSample> {
    let baseline = (1..).zip(baseline);
    let baseline = baseline.map(|(number, changes)| sample(number, changes));
    let compared = (11..).zip(compared);
    let compared = compared.map(|(number, changes)| experiment(number, changes));
    baseline.chain(compared).collect()
}

fn took(millis: u64) -> Value {
    json!({ "/wallTimeMs": millis })
}

fn used(tokens: Option<u64>) -> Value {
    let usage = |tokens| json!({"inputTokens": tokens, "outputTokens": 1, "complete": true});
    json!({ "/tokenUsage": tokens.map(usage) })
}

/// Only the known part of the tokens.
fn partly_used(tokens: u64) -> Value {
    json!({"/tokenUsage": {"inputTokens": tokens, "outputTokens": 1, "complete": false}})
}

fn times(baseline: &[u64], compared: &[u64]) -> Vec<StoredSample> {
    let of = |values: &[u64]| values.iter().map(|value| took(*value)).collect();
    sides(of(baseline), of(compared))
}

fn tokens(baseline: &[u64], compared: &[u64]) -> Vec<StoredSample> {
    let of = |values: &[u64]| values.iter().map(|value| used(Some(*value))).collect();
    sides(of(baseline), of(compared))
}

fn drawn(samples: Vec<StoredSample>, style: Style) -> String {
    let comparison = compare(&request(EXPERIMENT), samples).assert_value();
    comparison.text(&style)
}

fn plain(samples: Vec<StoredSample>) -> String {
    drawn(samples, Style::default())
}

/// The lines of one measurement below its name.
fn rows<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let lines = text.lines().skip_while(|line| *line != name).skip(1);
    let rows: Vec<_> = lines.take_while(|line| line.starts_with("  ")).collect();
    assert!(!rows.is_empty(), "{name} in {text}");
    rows
}

/// The cells of the graph in one row.
fn cells(row: &str) -> String {
    let cells: String = row.chars().skip(GRAPH).take(CELLS).collect();
    format!("{cells:<CELLS$}")
}

fn graphs(samples: Vec<StoredSample>, name: &str) -> [String; 3] {
    let text = plain(samples);
    let graphs: Vec<_> = rows(&text, name).into_iter().map(cells).collect();
    graphs.try_into().assert_value()
}

/// The cells of a graph from symbols and the column relative to the centre at which they start.
fn at(pieces: &[(isize, &str)]) -> String {
    let mut cells = vec![' '; CELLS];
    for (offset, symbols) in pieces {
        let start = HALF.checked_add_signed(*offset).assert_value();
        for (cell, symbol) in cells[start..].iter_mut().zip(symbols.chars()) {
            *cell = symbol;
        }
    }
    cells.into_iter().collect()
}

fn example() -> Vec<StoredSample> {
    let baseline = (0..8).map(|index| {
        json!({
            "/startedAt": NOW - DAY + index as u64 * HOUR,
            "/wallTimeMs": ([840, 841, 900, 920, 922, 960, 1_200, 2_880][index] * SECOND),
            "/time": {"totalMs": null, "agentMs": null, "waitingMs": null, "outsideNodesMs": null,
                "toolMs": ([360, 361, 380, 392, 394, 414, 430, 444][index] * SECOND)},
            "/tokenUsage": {
                "inputTokens": ([310, 311, 330, 332, 333, 340, 380, 402][index] * 1_000),
                "outputTokens": ([120, 121, 130, 136, 137, 142, 160, 174][index] * 100),
                "complete": true},
            "/cost": {"usd": ([1.74, 1.75, 1.80, 1.82, 1.84, 1.88, 2.00, 2.20][index]),
                "complete": true},
            "/loopIterations": 1,
            "/conditions/graph/digest": "3b9d".repeat(16),
        })
    });
    let compared = (0..5).map(|index| {
        json!({
            "/wallTimeMs": ([540, 600, 630, 660, 1_140][index] * SECOND),
            "/time": {"totalMs": null, "agentMs": null, "waitingMs": null, "outsideNodesMs": null,
                "toolMs": ([366, 380, 390, 402, 420][index] * SECOND)},
            "/tokenUsage": {
                "inputTokens": ([230, 240, 251, 262, 350][index] * 1_000),
                "outputTokens": ([205, 210, 221, 235, 268][index] * 1_000),
                "complete": true},
            "/loopIterations": ([1, 2, 2, 2, 4][index]),
            "/conditions/graph/digest": "77e0".repeat(16),
            "/tags": {"build": "3f9c2ab"},
            VERSION: null,
        })
    });
    sides(baseline.collect(), compared.collect())
}

const EXAMPLE: &str = "\
── fix ─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
○ BASELINE  latest baseline, last 7 days · 8 samples, 8 succeeded
  2026-12-27 10:00 UTC  <1>  succeeded
  2026-12-27 11:00 UTC  <2>  succeeded
  2026-12-27 12:00 UTC  <3>  succeeded
  2026-12-27 13:00 UTC  <4>  succeeded
  2026-12-27 14:00 UTC  <5>  succeeded
  2026-12-27 15:00 UTC  <6>  succeeded
  2026-12-27 16:00 UTC  <7>  succeeded
  2026-12-27 17:00 UTC  <8>  succeeded

● COMPARED  experiment \"terse prompt\" · 5 samples, 5 succeeded
  2026-12-28 09:00 UTC  <11>  succeeded
  2026-12-28 09:00 UTC  <12>  succeeded
  2026-12-28 09:00 UTC  <13>  succeeded
  2026-12-28 09:00 UTC  <14>  succeeded
  2026-12-28 09:00 UTC  <15>  succeeded
── Time ────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
                         -4h   -30m   -5m  -1m    0    +1m  +5m  +30m    +4h   Majority range (full range)
wallTimeMs
  baseline       15m 21s                   ───────○─────           ◦         14m 00s - 16m 00s (14m 00s - 48m 00s)
  compared       10m 30s              ━●          │         •                9m 00s - 11m 00s (9m 00s - 19m 00s)
  delta          -4m 51s               ███████████│                          -31.6%
┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄
delivery.timeMs
  baseline           0ms                          ○                          0ms - 0ms
  compared           0ms                          ●                          0ms - 0ms
  delta              0ms                          │                          n/a
┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄
time.toolMs
  baseline        6m 33s                     ─────○──── ◦                    6m 00s - 6m 54s (6m 00s - 7m 24s)
  compared        6m 30s                      ━━━●━━━ •                      6m 06s - 6m 42s (6m 06s - 7m 00s)
  delta              -3s                         █│                          -0.8%
── Tokens and cost ─────────────────────────────────────────────────────────────────────────────────────────────────────────
                         ÷10          ÷3  ÷2    same    ×2  ×3           ×10   Majority range (full range)
tokenUsage.inputTokens
  baseline       332,500                         ─○ ◦                        310,000 - 340,000 (310,000 - 402,000)
  compared       251,000                      ━●━ │•                         230,000 - 262,000 (230,000 - 350,000)
  delta          -81,500                       ███│                          -24.5%
┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄
tokenUsage.outputTokens
  baseline        13,650                         ─○  ◦                       12,000 - 14,200 (12,000 - 17,400)
  compared       221,000                          │                       ▶  205,000 - 235,000 (205,000 - 268,000)
  delta         +207,350                          │███████████████████████▶  +1,519.0%
┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄
cost.usd
  baseline         $1.83                                                     $1.74 - $1.88 ($1.74 - $2.20)
  compared       unknown
  delta              n/a
── Counts ──────────────────────────────────────────────────────────────────────────────────────────────────────────────────
                                                                             Majority range (full range)
loopIterations
  baseline             1                                                     1 - 1
  compared             2                                                     1 - 2 (1 - 4)
  delta               +1                                                     +100.0%
── Starting conditions ─────────────────────────────────────────────────────────────────────────────────────────────────────
                                      baseline            compared
graph                                 3b9d3b9d3b9d        77e077e077e0
tags.build                            not present         3f9c2ab
── Notes ───────────────────────────────────────────────────────────────────────────────────────────────────────────────────
Differences are the median of the compared side minus the median of the baseline.
Unknown on both sides: time.totalMs, time.agentMs, time.waitingMs, time.outsideNodesMs, \
tokenUsage.cacheReadInputTokens, tokenUsage.cacheCreationInputTokens, retries, executions, attemptRetries
Cannot be confirmed as equal, because a value is unknown: nodes.worker.harnessVersion
";

#[test]
fn the_card_has_the_layout_of_the_example() {
    let expected = (1..=15).fold(EXAMPLE.to_owned(), |text, number| {
        text.replace(&format!("<{number}>"), &id(number))
    });
    let text = plain(example());
    for (line, expected) in text.lines().zip(expected.lines()) {
        assert_eq!(line, expected);
    }
    assert_eq!(text, expected);
}

#[test]
fn a_drift_states_what_both_sides_are() {
    let samples = || {
        vec![
            started(1, NOW - 5),
            started(2, NOW - 4),
            started(3, NOW - 3),
        ]
    };
    for (window_days, days) in [(1, "last day"), (30, "last 30 days")] {
        let request = Request {
            window_days,
            ..request(None)
        };
        let text = compare(&request, samples()).assert_value();
        let text = text.text(&Style::default());
        let header: Vec<_> = text.lines().filter(|line| line.contains(" · ")).collect();
        assert_eq!(
            header,
            [
                format!("○ BASELINE  earlier baselines, {days} · 2 samples, 2 succeeded"),
                "● COMPARED  newest baseline sample · 1 sample, 1 succeeded".to_owned(),
            ]
        );
    }
}

mod ranges {
    use super::*;

    /// The right column of both sides.
    fn written(samples: Vec<StoredSample>) -> [String; 2] {
        let text = plain(samples);
        let rows = rows(&text, "tokenUsage.inputTokens");
        [rows[0], rows[1]].map(|row| row.chars().skip(77).collect())
    }

    #[test]
    fn one_to_four_samples_show_the_full_range_only_when_it_differs() {
        for (values, range) in [
            (&[100][..], "100 - 100"),
            (&[100, 140], "100 - 140"),
            (&[100, 120, 140], "100 - 140"),
            (&[100, 110, 120, 140], "100 - 120 (100 - 140)"),
        ] {
            assert_eq!(written(tokens(values, &[100])), [range, "100 - 100"]);
            assert_eq!(written(tokens(&[100], values)), ["100 - 100", range]);
        }
    }

    #[test]
    fn an_outlier_on_either_side_is_a_small_point_beside_the_line() {
        // The centre is 2,000. 1,000 is 7 cells to the left, 4,000 is 7 to the right.
        let low = [1_000, 2_000, 2_000, 2_400];
        let high = [1_700, 2_000, 2_000, 4_000];
        assert_eq!(
            graphs(tokens(&low, &high), "tokenUsage.inputTokens"),
            [
                at(&[(-7, "◦"), (0, "○──")]),
                at(&[(-2, "━━●"), (7, "•")]),
                at(&[(0, "│")]),
            ]
        );
        assert_eq!(
            graphs(tokens(&high, &low), "tokenUsage.inputTokens"),
            [
                at(&[(-2, "──○"), (7, "◦")]),
                at(&[(-7, "•"), (0, "●━━")]),
                at(&[(0, "│")]),
            ]
        );
    }

    #[test]
    fn missing_and_incomplete_values_are_stated_beside_the_ranges() {
        let baseline = vec![used(Some(100)), used(None), used(Some(400))];
        let text = plain(sides(baseline, vec![partly_used(500)]));
        let rows = rows(&text, "tokenUsage.inputTokens");
        let line = |left: &str, graph: &str, right: &str| format!("{left:<GRAPH$}{graph}  {right}");
        assert_eq!(
            rows,
            [
                line(
                    "  baseline           250",
                    &at(&[(-10, "──────────○─────")]),
                    "100 - 400  2 of 3 known"
                ),
                line(
                    "  compared           500*",
                    &at(&[(0, "│      ●")]),
                    "500 - 500*"
                ),
                line(
                    "  delta             +250*",
                    &at(&[(0, "│███████")]),
                    "+100.0%"
                ),
            ]
        );
        assert_contains(&text, &["\n* incomplete: "]);
        assert!(!plain(tokens(&[1], &[1])).contains("incomplete"));
    }
}

mod scales {
    use super::*;

    const LEFT: isize = -24;

    #[test]
    fn the_ends_of_the_time_scale_are_four_hours_away() {
        let bar = "█".repeat(HALF);
        let clipped = "█".repeat(HALF - 1);
        for (value, median, delta) in [
            (HOUR, (LEFT, "●"), (LEFT, format!("{bar}│"))),
            (HOUR - 1, (LEFT, "◀"), (LEFT, format!("◀{clipped}│"))),
            (0, (LEFT, "◀"), (LEFT, format!("◀{clipped}│"))),
            (9 * HOUR, (24, "●"), (0, format!("│{bar}"))),
            (9 * HOUR + 1, (24, "▶"), (0, format!("│{clipped}▶"))),
        ] {
            assert_eq!(
                graphs(times(&[5 * HOUR], &[value]), "wallTimeMs"),
                [
                    at(&[(0, "○")]),
                    at(&[(0, "│"), median]),
                    at(&[(delta.0, &delta.1)])
                ],
                "{value}"
            );
        }
    }

    #[test]
    fn the_ends_of_the_ratio_scale_are_a_tenth_and_ten_times() {
        let bar = "█".repeat(HALF);
        let clipped = "█".repeat(HALF - 1);
        for (value, median, delta) in [
            (70, (LEFT, "●"), (LEFT, format!("{bar}│"))),
            (69, (LEFT, "◀"), (LEFT, format!("◀{clipped}│"))),
            (0, (LEFT, "◀"), (LEFT, format!("◀{clipped}│"))),
            (7_000, (24, "●"), (0, format!("│{bar}"))),
            (7_001, (24, "▶"), (0, format!("│{clipped}▶"))),
        ] {
            assert_eq!(
                graphs(tokens(&[700], &[value]), "tokenUsage.inputTokens"),
                [
                    at(&[(0, "○")]),
                    at(&[(0, "│"), median]),
                    at(&[(delta.0, &delta.1)])
                ],
                "{value}"
            );
        }
        let text = plain(tokens(&[700], &[0]));
        let delta = rows(&text, "tokenUsage.inputTokens")[2];
        assert_contains(delta, &["  delta             -700  ◀", "│", "  -100.0%"]);
    }

    #[test]
    fn lines_and_small_points_beyond_a_scale_end_in_an_arrow() {
        let half = "━".repeat(HALF - 1);
        // Three values, so the line goes from the first to the last one.
        let line = at(&[(LEFT, &format!("◀{half}●{half}▶"))]);
        let beyond = [1, 5 * HOUR, 10 * HOUR];
        assert_eq!(
            graphs(times(&[5 * HOUR], &beyond), "wallTimeMs")[1],
            line,
            "time"
        );
        let beyond = graphs(tokens(&[700], &[1, 700, 9_000]), "tokenUsage.inputTokens");
        assert_eq!(beyond[1], line);
        // Four of five values make the line, so the last one is only a small point.
        for (outlier, arrow) in [(1, (LEFT, "◀")), (9_000, (24, "▶"))] {
            let values = [700, 700, 700, 700, outlier];
            let compared = graphs(tokens(&[700], &values), "tokenUsage.inputTokens");
            assert_eq!(compared[1], at(&[(0, "●"), arrow]), "{outlier}");
            let baseline = graphs(tokens(&values, &[700]), "tokenUsage.inputTokens");
            assert_eq!(baseline[0], at(&[(0, "○"), arrow]), "{outlier}");
        }
        for (outlier, arrow) in [(1, (LEFT, "◀")), (10 * HOUR, (24, "▶"))] {
            let time = 5 * HOUR;
            let values = [time, time, time, time, outlier];
            let compared = graphs(times(&[time], &values), "wallTimeMs");
            assert_eq!(compared[1], at(&[(0, "●"), arrow]), "{outlier}");
        }
    }

    #[test]
    fn nothing_is_a_multiple_of_zero_but_a_time_has_a_distance_to_it() {
        let text = plain(tokens(&[0], &[70]));
        assert_eq!(
            rows(&text, "tokenUsage.inputTokens"),
            [
                format!("  baseline{:13}0{:53}0 - 0", "", ""),
                format!("  compared{:12}70{:53}70 - 70", "", ""),
                format!("  delta{:14}+70{:53}n/a", "", ""),
            ]
        );
        let text = plain(times(&[0], &[60_000]));
        assert_eq!(
            rows(&text, "wallTimeMs"),
            [
                format!("  baseline           0ms{:26}○{:26}0ms - 0ms", "", ""),
                format!(
                    "  compared        1m 00s{:26}│     ●{:20}1m 00s - 1m 00s",
                    "", ""
                ),
                format!("  delta          +1m 00s{:26}│██████{:20}n/a", "", ""),
            ]
        );
    }

    #[test]
    fn an_axis_is_shown_once_and_only_above_a_graph() {
        let text = plain(example());
        for label in ["-30m", "same"] {
            assert_eq!(text.matches(label).count(), 1, "{text}");
        }
        let text = plain(tokens(&[0], &[0]));
        let mut axis = text
            .lines()
            .skip_while(|line| !line.starts_with("── Tokens"));
        let heading = format!("{:77}Majority range (full range)", "");
        // The output tokens still have a graph.
        assert_contains(axis.nth(1).assert_value(), &["same"]);
        let nothing =
            json!({"/tokenUsage": {"inputTokens": 0, "outputTokens": 0, "complete": true}});
        let text = plain(sides(vec![nothing.clone()], vec![nothing]));
        let mut axis = text
            .lines()
            .skip_while(|line| !line.starts_with("── Tokens"));
        assert_eq!(axis.nth(1), Some(heading.as_str()));
    }
}

#[test]
fn a_measurement_that_one_side_does_not_know_has_numbers_only() {
    for (baseline, compared, rows_of_sides) in [
        (Some(5), None, ["             5", "       unknown"]),
        (None, Some(5), ["       unknown", "             5"]),
    ] {
        let text = plain(sides(vec![used(baseline)], vec![used(compared)]));
        let range = |tokens: Option<u64>| {
            tokens.map_or_else(String::new, |tokens| {
                format!("{:53}{tokens} - {tokens}", "")
            })
        };
        assert_eq!(
            rows(&text, "tokenUsage.inputTokens"),
            [
                format!("  baseline{}{}", rows_of_sides[0], range(baseline)),
                format!("  compared{}{}", rows_of_sides[1], range(compared)),
                "  delta              n/a".to_owned(),
            ]
        );
    }
    // Unknown on both sides: no rows and no section, but a note.
    let text = plain(sides(vec![used(None)], vec![used(None)]));
    assert!(!text.contains("Tokens and cost"), "{text}");
    assert!(!above_notes(&text).contains("tokenUsage"), "{text}");
    let notes = notes_of(&text);
    let unknown: Vec<_> = notes
        .iter()
        .filter(|note| note.starts_with("Unknown on both sides: "))
        .collect();
    assert_eq!(unknown.len(), 1);
    assert_contains(
        unknown[0],
        &["tokenUsage.inputTokens, tokenUsage.outputTokens"],
    );
}

#[test]
fn a_side_with_two_groups_is_named_in_a_note() {
    let two = [234, 238, 820, 824].map(|seconds| seconds * SECOND);
    let samples = times(&two, &[234 * SECOND]);
    let (document, text) = compared(EXPERIMENT, samples);
    let note = "wallTimeMs: baseline has two groups, 2 samples near 3m 56s and 2 near 13m 42s";
    let notes = document["notes"].as_array().assert_value();
    assert_eq!(notes.last(), Some(&json!(note)));
    assert!(notes_of(&text).contains(&note), "{text}");
    let baseline = &measured(&document, "wallTimeMs")["baseline"];
    assert_eq!(
        baseline["majorityRange"],
        json!({"minimum": 234_000, "maximum": 820_000})
    );
}

#[test]
fn a_group_with_incomplete_values_is_marked_in_its_note() {
    let baseline = vec![
        partly_used(100_000),
        partly_used(102_000),
        used(Some(330_000)),
        used(Some(332_000)),
    ];
    let samples = sides(baseline, vec![used(Some(100_000))]);
    let (document, text) = compared(EXPERIMENT, samples);
    let note = "tokenUsage.inputTokens: baseline has two groups, 2 samples near 101,000* and 2 near \
                331,000";
    let notes = document["notes"].as_array().assert_value();
    assert_eq!(notes.last(), Some(&json!(note)));
    let notes = notes_of(&text);
    assert!(notes.contains(&note), "{text}");
    let explained = notes.iter().filter(|note| note.starts_with("* incomplete"));
    assert_eq!(explained.count(), 1, "{text}");
}

mod gradings {
    use super::*;

    fn reviewed(findings: [u64; 3]) -> Value {
        json!({"/gradings": [review('c', findings)]})
    }

    #[test]
    fn findings_are_rows_without_a_graph() {
        let text = plain(sides(
            vec![
                reviewed([1, 0, 2]),
                reviewed([3, 0, 2]),
                reviewed([1, 0, 2]),
            ],
            vec![reviewed([4, 0, 0]); 3],
        ));
        let section = text.split_once("── Gradings ").assert_value().1;
        let section = section.split_once("── Notes ").assert_value().0;
        let separator = "┄".repeat(124);
        let expected = [
            format!("review cccccccccccc{:58}Majority range (full range)", ""),
            "high".to_owned(),
            format!("  baseline             1{:53}1 - 3", ""),
            format!("  compared             4{:53}4 - 4", ""),
            format!("  delta               +3{:53}+300.0%", ""),
            separator.clone(),
            "medium".to_owned(),
            format!("  baseline             0{:53}0 - 0", ""),
            format!("  compared             0{:53}0 - 0", ""),
            format!("  delta                0{:53}n/a", ""),
            separator,
            "low".to_owned(),
            format!("  baseline             2{:53}2 - 2", ""),
            format!("  compared             0{:53}0 - 0", ""),
            format!("  delta               -2{:53}-100.0%", ""),
            "results".to_owned(),
            format!("  baseline  {}  1 high, 0 medium, 2 low", id(1)),
        ];
        let lines: Vec<_> = section.lines().skip(1).take(expected.len()).collect();
        assert_eq!(lines, expected);
    }

    #[test]
    fn two_groups_of_findings_are_a_warning_of_their_grader() {
        let high = |count| reviewed([count, 0, 0]);
        let samples = sides(
            [0, 0, 6, 7].map(high).to_vec(),
            [1, 1, 1].map(high).to_vec(),
        );
        let (document, text) = compared(EXPERIMENT, samples);
        let warning = "high: baseline has two groups, 2 samples near 0 and 2 near 6.5";
        let group = &document["gradings"]["groups"][0];
        assert_eq!(group["warnings"], json!([warning]));
        let note = format!("Warning: review cccccccccccc: {warning}");
        assert!(notes_of(&text).contains(&note.as_str()), "{text}");
    }

    #[test]
    fn gradings_without_any_result_are_only_a_note() {
        let ungraded = || json!({"/gradings": [check('b', not_graded())]});
        let text = plain(sides(vec![ungraded()], vec![ungraded()]));
        assert!(!text.contains("── Gradings"), "{text}");
        assert_contains(
            &text,
            &["\nGradings are not compared for 1 sample of the baseline "],
        );
    }
}

mod terminals {
    use super::*;

    fn narrow(samples: Vec<StoredSample>, width: usize) -> String {
        let style = Style {
            width: Some(width),
            colour: false,
        };
        drawn(samples, style)
    }

    /// The lines from the first measurement to the starting conditions.
    fn measurements(text: &str) -> Vec<&str> {
        let lines = text
            .lines()
            .skip_while(|line| !line.starts_with("── Time "));
        lines
            .take_while(|line| !line.starts_with("── Starting "))
            .collect()
    }

    fn columns(line: &str) -> usize {
        line.chars().count()
    }

    #[test]
    fn the_measurements_fit_and_keep_their_graph() {
        let full = plain(example());
        let graph = |text: &str| -> Vec<_> {
            rows(text, "wallTimeMs")
                .into_iter()
                .filter(|row| !row.starts_with("   "))
                .map(cells)
                .collect()
        };
        for width in [200, 124, 114, 113, 100, 94, 93, 80, 76] {
            let text = narrow(example(), width);
            for line in measurements(&text) {
                assert!(columns(line) <= width, "{width}: {line}");
            }
            assert_eq!(graph(&text), graph(&full), "{width}");
            let title = text.lines().next().map(columns);
            assert_eq!(title, Some(width.min(124)));
            assert_eq!(text == full, width >= 124, "{width}");
        }
        // Below the width of the graph the terminal wraps.
        assert_eq!(graph(&narrow(example(), 40)), graph(&full));
        assert!(narrow(example(), 1).starts_with("── fix\n"));
    }

    #[test]
    fn at_100_columns_the_full_range_has_its_own_line() {
        let text = narrow(example(), 100);
        let mut lines = measurements(&text).into_iter().skip(1);
        assert_contains(lines.next().assert_value(), &["+4h   Majority range"]);
        assert_eq!(lines.next(), Some(&*format!("{:79}(full range)", "")));
        assert_eq!(
            rows(&text, "wallTimeMs"),
            [
                "  baseline       15m 21s                   ───────○─────           ◦         14m 00s - 16m 00s".to_owned(),
                format!("{:77}(14m 00s - 48m 00s)", ""),
                "  compared       10m 30s              ━●          │         •                9m 00s - 11m 00s".to_owned(),
                format!("{:77}(9m 00s - 19m 00s)", ""),
                "  delta          -4m 51s               ███████████│                          -31.6%".to_owned(),
            ]
        );
    }

    #[test]
    fn at_80_columns_all_ranges_are_below_their_row() {
        let text = narrow(example(), 80);
        let mut lines = measurements(&text).into_iter().skip(1);
        assert_eq!(
            lines.next(),
            Some("                         -4h   -30m   -5m  -1m    0    +1m  +5m  +30m    +4h")
        );
        let heading = format!("{:26}Majority range (full range)", "");
        assert_eq!(lines.next(), Some(heading.as_str()));
        assert_eq!(
            rows(&text, "wallTimeMs"),
            [
                "  baseline       15m 21s                   ───────○─────           ◦".to_owned(),
                format!("{:26}14m 00s - 16m 00s (14m 00s - 48m 00s)", ""),
                "  compared       10m 30s              ━●          │         •".to_owned(),
                format!("{:26}9m 00s - 11m 00s (9m 00s - 19m 00s)", ""),
                "  delta          -4m 51s               ███████████│".to_owned(),
                format!("{:26}-31.6%", ""),
            ]
        );
        assert_eq!(
            rows(&text, "cost.usd").last(),
            Some(&"  delta              n/a")
        );
        let mut counts = text
            .lines()
            .skip_while(|line| !line.starts_with("── Counts "));
        assert_eq!(counts.nth(1), Some(heading.as_str()));
    }

    #[test]
    fn long_ranges_are_split_below_their_row_as_well() {
        let million = 1_000_000;
        let values = [101, 102, 103, 400].map(|value| Some(value * million));
        let baseline = values.iter().map(|value| used(*value));
        let baseline: Vec<_> = baseline.chain([used(None)]).collect();
        let text = narrow(sides(baseline, vec![used(Some(million))]), 80);
        let lines = measurements(&text);
        assert!(lines.iter().all(|line| columns(line) <= 80), "{text}");
        assert_eq!(
            rows(&text, "tokenUsage.inputTokens")[1..3],
            [
                format!("{:26}101,000,000 - 103,000,000  4 of 5 known", ""),
                format!("{:26}(101,000,000 - 400,000,000)", ""),
            ]
        );
    }

    #[test]
    fn a_number_that_is_too_wide_moves_every_measurement() {
        let hours = 1_000 * HOUR;
        let text = plain(times(&[2 * hours], &[0]));
        let moved = " ".repeat("-2000h 00m 00s".len() - 12);
        assert_contains(
            &text,
            &[
                &format!("\n                         {moved}-4h   -30m"),
                &format!("\n  delta     -2000h 00m 00s  ◀{}│", "█".repeat(23)),
                &format!("\n  delta              {moved}0ms{:26}│{:26}n/a\n", "", ""),
            ],
        );
    }

    /// The text without its escape sequences, and those.
    fn stripped(text: &str) -> (String, Vec<&str>) {
        let mut pieces = text.split("\u{1b}[");
        let mut plain = pieces.next().assert_value().to_owned();
        let mut codes = Vec::new();
        for piece in pieces {
            let (code, rest) = piece.split_once('m').assert_value();
            codes.push(code);
            plain.push_str(rest);
        }
        (plain, codes)
    }

    #[test]
    fn colour_changes_nothing_but_the_colour() {
        for width in [None, Some(100), Some(80)] {
            let style = |colour| Style { width, colour };
            let plain = drawn(example(), style(false));
            assert!(!plain.contains('\u{1b}'));
            let coloured = drawn(example(), style(true));
            let (text, mut codes) = stripped(&coloured);
            assert_eq!(text, plain);
            codes.sort_unstable();
            codes.dedup();
            // Cyan, magenta and dim, but neither red nor green.
            assert_eq!(codes, ["0", "2", "35", "36"]);
        }
    }

    #[test]
    fn an_increase_has_the_colours_of_a_decrease() {
        let style = Style {
            width: None,
            colour: true,
        };
        let codes = |samples| {
            let text = drawn(samples, style);
            let rows = text
                .lines()
                .skip_while(|line| *line != "wallTimeMs")
                .skip(1);
            let codes = rows.take(3).map(|row| {
                let mut codes = stripped(row).1;
                codes.sort_unstable();
                codes.into_iter().map(str::to_owned).collect::<Vec<_>>()
            });
            codes.collect::<Vec<_>>()
        };
        let (fast, slow) = (60 * SECOND, 600 * SECOND);
        let increase = codes(times(&[fast], &[slow]));
        assert_eq!(increase, codes(times(&[slow], &[fast])));
        assert_eq!(
            increase,
            [vec!["0", "36"], vec!["0", "0", "2", "35"], vec!["0", "2"]]
        );
    }
}

#[test]
fn no_line_ends_with_a_space() {
    let style = |width| Style {
        width,
        colour: false,
    };
    let graded = json!({"/gradings": [check('b', passed()), review('c', [1, 0, 0])]});
    for width in [None, Some(100), Some(80), Some(30)] {
        for samples in [example(), sides(vec![graded.clone()], vec![graded.clone()])] {
            let text = drawn(samples, style(width));
            assert!(text.lines().all(|line| line == line.trim_end()), "{text}");
        }
    }
}
