//! How values are written for people. The values of the JSON document never go through here, but the
//! sentences in its `notes` and `warnings` do.
use std::collections::BTreeSet;
use std::path::Path;

use openengine_cluster_protocol::UnixTimestampMillis;
use serde_json::Value;
use time::OffsetDateTime;
use unicode_width::UnicodeWidthStr as _;

use super::grading::GradingResult;
use super::measurements::Unit;
use super::parts::PartValue;
use super::sample::Outcome;
use crate::active_memory::hooks::native::shell_quote;

pub(super) const UNKNOWN: &str = "unknown";
/// Explains the mark of incomplete values.
pub(super) const INCOMPLETE: &str = "* incomplete: a part of the work reported no value, so this is \
                                     only the known part";
/// Why nobody can tell whether listed parts are equal.
pub(super) const UNCERTAIN: &str = "a value is unknown or left to the harness";
const DIGEST_LENGTH: usize = 64;
const SHORT_DIGEST_LENGTH: usize = 12;
const MILLIS_PER_SECOND: u64 = 1_000;

/// Stands directly behind an amount.
pub(super) fn mark(incomplete: bool) -> &'static str {
    if incomplete { "*" } else { "" }
}

/// Stored text can hold anything, also sequences that would control the terminal or reorder the line.
pub(super) fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        let reorders = matches!(
            character,
            '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        );
        if character.is_control() || reorders {
            escaped.extend(character.escape_default());
        } else {
            escaped.push(character);
        }
    }
    escaped
}

pub(super) fn quoted(text: &str) -> String {
    format!("\"{}\"", escape(text))
}

/// `text` as one argument that can be pasted into a shell.
pub(super) fn shell_argument(text: &str) -> String {
    shell_quote(Path::new(text))
}

pub(super) fn short_digest(digest: &str) -> String {
    escape(digest).chars().take(SHORT_DIGEST_LENGTH).collect()
}

/// UTC. A time that no calendar has is written as it is stored.
pub(super) fn time(at: UnixTimestampMillis) -> String {
    calendar_time(at, |at| format!(":{:02}", at.second()))
}

/// The same without the seconds.
pub(super) fn minute(at: UnixTimestampMillis) -> String {
    calendar_time(at, |_| String::new())
}

fn calendar_time(at: UnixTimestampMillis, seconds: fn(OffsetDateTime) -> String) -> String {
    let nanos = i128::from(at.get()) * 1_000_000;
    match OffsetDateTime::from_unix_timestamp_nanos(nanos) {
        Ok(at) => format!(
            "{:04}-{:02}-{:02} {:02}:{:02}{} UTC",
            at.year(),
            u8::from(at.month()),
            at.day(),
            at.hour(),
            at.minute(),
            seconds(at)
        ),
        Err(_) => format!("{} ms since 1970", at.get()),
    }
}

/// "1 sample", "2 samples".
pub(super) fn count(number: usize, noun: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {noun}{plural}")
}

pub(super) fn outcome(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Succeeded {} => "succeeded".to_owned(),
        Outcome::Failed { reason } => format!("failed: {}", escape(reason)),
    }
}

pub(super) fn grading_result(result: &GradingResult) -> String {
    match result {
        GradingResult::Passed { .. } => "passed".to_owned(),
        GradingResult::Failed {
            exit_code: Some(code),
        } => format!("failed with exit code {code}"),
        GradingResult::Failed { exit_code: None } => "failed by a signal".to_owned(),
        GradingResult::Reviewed { high, medium, low } => {
            format!("{high} high, {medium} medium, {low} low")
        }
        GradingResult::NotGraded { reason } => format!("no result: {}", escape(reason)),
    }
}

pub(super) fn part_value(value: &PartValue) -> String {
    match value {
        PartValue::Unknown => UNKNOWN.to_owned(),
        PartValue::NotReached => "not reached".to_owned(),
        PartValue::HarnessDefault => "harness default".to_owned(),
        PartValue::ReasoningNotEnabled => "reasoning not enabled".to_owned(),
        PartValue::Absent => "not present".to_owned(),
        PartValue::Known(Value::String(text)) if is_digest(text) => short_digest(text),
        PartValue::Known(Value::String(text)) if !text.is_empty() => escape(text),
        // The models of a node. A comma would look like the next sample's value.
        PartValue::Known(Value::Array(models)) => {
            let models = models.iter().map(|model| match model {
                Value::String(model) => escape(model),
                other => escape(&other.to_string()),
            });
            models.collect::<Vec<_>>().join(" + ")
        }
        PartValue::Known(value) => escape(&value.to_string()),
    }
}

/// An entry of a list of parts.
pub(super) trait ListedPart {
    fn part(&self) -> &str;
    /// Whether one row can stand for both nodes, whose efforts these are.
    fn same_effort(&self, other: &Self) -> bool;
}

/// The name and the entry of each row. A single row stands for the efforts of all agent nodes when all
/// of them are listed alike. `efforts` names those parts.
pub(super) fn part_rows<'a, T: ListedPart>(
    listed: &'a [T],
    efforts: &BTreeSet<String>,
) -> Vec<(String, &'a T)> {
    let is_effort = |entry: &&T| efforts.contains(entry.part());
    let first = listed.iter().find(is_effort);
    let alike = first.map_or(0, |first| {
        let alike = listed.iter().filter(is_effort);
        alike.filter(|entry| first.same_effort(entry)).count()
    });
    let first = first.filter(|_| alike > 1 && alike == efforts.len());
    let rows = listed.iter().filter_map(|entry| match first {
        Some(first) if efforts.contains(entry.part()) => (first.part() == entry.part())
            .then(|| (format!("effort (all {alike} agent nodes)"), entry)),
        _ => Some((escape(entry.part()), entry)),
    });
    rows.collect()
}

fn is_digest(text: &str) -> bool {
    text.len() == DIGEST_LENGTH && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `value` is not negative.
pub(super) fn amount(unit: Unit, value: f64) -> String {
    match unit {
        Unit::Milliseconds => duration(value),
        Unit::Usd => dollars(value),
        Unit::Tokens | Unit::Count => grouped(value),
    }
}

pub(super) fn signed(value: f64, write: impl Fn(f64) -> String) -> String {
    let sign = if value < 0.0 {
        "-"
    } else if value > 0.0 {
        "+"
    } else {
        ""
    };
    format!("{sign}{}", write(value.abs()))
}

/// `value` is not negative.
pub(super) fn percent(value: f64) -> String {
    format!("{}%", group_whole(&format!("{value:.1}")))
}

pub(super) fn percentage_points(value: f64) -> String {
    format!("{value:.1} percentage points")
}

/// The difference between two medians, not negative. When both medians are written in whole seconds, it
/// is as well.
pub(super) fn difference(unit: Unit, value: f64, medians: [f64; 2]) -> String {
    const MINUTE: f64 = 60_000.0;
    let whole = unit == Unit::Milliseconds && medians.iter().all(|median| *median >= MINUTE);
    let seconds = (value / 1_000.0).round();
    if !whole || value < 1_000.0 {
        amount(unit, value)
    } else if seconds < 60.0 {
        format!("{seconds:.0}s")
    } else {
        duration(seconds * 1_000.0)
    }
}

fn duration(millis: f64) -> String {
    let millis = millis.round() as u64;
    if millis < MILLIS_PER_SECOND {
        return format!("{millis}ms");
    }
    let tenths = millis.saturating_add(50) / 100;
    if tenths < 600 {
        return format!("{}.{}s", tenths / 10, tenths % 10);
    }
    let seconds = millis.saturating_add(500) / MILLIS_PER_SECOND;
    let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    if hours == 0 {
        format!("{minutes}m {seconds:02}s")
    } else {
        format!("{hours}h {minutes:02}m {seconds:02}s")
    }
}

fn dollars(usd: f64) -> String {
    if usd > 0.0 && usd < 0.0001 {
        "<$0.0001".to_owned()
    } else if usd < 1.0 {
        format!("${usd:.4}")
    } else {
        format!("${}", group_whole(&format!("{usd:.2}")))
    }
}

/// Only a median can be a fraction, which is then a half.
fn grouped(value: f64) -> String {
    let text = if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    group_whole(&text)
}

/// Groups the digits before the decimal point.
fn group_whole(number: &str) -> String {
    match number.split_once('.') {
        Some((whole, fraction)) => format!("{}.{fraction}", group_digits(whole)),
        None => group_digits(number),
    }
}

fn group_digits(digits: &str) -> String {
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// `text` filled with spaces up to `width` columns.
pub(super) fn padded(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(text.width())))
}

/// Rows with aligned columns, each line indented by `indent` spaces.
pub(super) fn table(indent: usize, rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or_default();
    let widths: Vec<_> = (0..columns)
        .map(|column| {
            let cells = rows.iter().filter_map(|row| row.get(column));
            cells.map(|cell| cell.width()).max().unwrap_or_default()
        })
        .collect();
    let mut table = String::new();
    for row in rows {
        let cells: Vec<_> = row
            .iter()
            .zip(&widths)
            .map(|(cell, width)| padded(cell, *width))
            .collect();
        table.push_str(&" ".repeat(indent));
        table.push_str(cells.join("  ").trim_end());
        table.push('\n');
    }
    table
}

#[cfg(test)]
#[path = "text/tests.rs"]
mod tests;
