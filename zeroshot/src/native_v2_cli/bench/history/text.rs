//! The history for the terminal.
use unicode_width::UnicodeWidthStr as _;

use super::{ChangedPart, ConditionsChange, Entry, GradingEntry, History, TaskChange};
use crate::native_v2_cli::bench::grading::GraderKind;
use crate::native_v2_cli::bench::measurements::MEASUREMENTS;
use crate::native_v2_cli::bench::sample::Role;
use crate::native_v2_cli::bench::text::{
    INCOMPLETE, UNCERTAIN, UNKNOWN, amount, count, escape, grading_result, outcome, padded,
    part_rows, part_value, quoted, short_digest, table, time,
};

/// Measurements of these groups have a line of their own, headed by the name of the group.
const GROUPS: [&str; 2] = ["time", "tokenUsage"];

impl History {
    pub(super) fn text(&self) -> String {
        let number = count(self.samples.len(), "sample");
        let mut text = format!("Scenario {}: {number}", self.scenario);
        if let Some(hint) = &self.hint {
            text.push_str(&format!("; {hint}\n"));
            return text;
        }
        text.push_str(", oldest first\n");
        let measurements = measurement_lines(&self.samples);
        for (entry, measurements) in self.samples.iter().zip(measurements) {
            text.push('\n');
            if let Some(change) = &entry.task_change {
                text.push_str(&task_change(change));
            }
            if let Some(change) = &entry.conditions_change {
                text.push_str(&conditions_change(change));
            }
            text.push_str(&heading(entry));
            text.push_str(&measurements);
            for grading in &entry.gradings {
                text.push_str(&format!("  {}\n", grading_line(grading)));
            }
        }
        let incomplete = |entry: &Entry| entry.measurements.values().any(|value| value.incomplete);
        if self.samples.iter().any(incomplete) {
            text.push_str(&format!("\n{INCOMPLETE}\n"));
        }
        text
    }
}

fn task_change(change: &TaskChange) -> String {
    format!(
        "~ The task changed since {}: samples before and after this point solved different tasks\n    \
         scenario digest  {} -> {}\n",
        escape(&change.since),
        short_digest(change.earlier.as_str()),
        short_digest(change.later.as_str())
    )
}

fn conditions_change(change: &ConditionsChange) -> String {
    let ConditionsChange {
        since,
        differences,
        unconfirmed,
        efforts,
    } = change;
    let since = escape(since);
    if differences.is_empty() {
        return format!(
            "~ The starting conditions may have changed since {since}: {UNCERTAIN}\n{}",
            changed_parts(&part_rows(unconfirmed, efforts))
        );
    }
    let mut text = format!(
        "~ The starting conditions changed since {since}\n{}",
        changed_parts(&part_rows(differences, efforts))
    );
    if !unconfirmed.is_empty() {
        text.push_str(&format!(
            "  these may be equal or not, because {UNCERTAIN}\n{}",
            changed_parts(&part_rows(unconfirmed, efforts))
        ));
    }
    text
}

fn changed_parts(parts: &[(String, &ChangedPart)]) -> String {
    let rows: Vec<_> = parts
        .iter()
        .map(|(name, changed)| {
            let values = [&changed.earlier, &changed.later].map(part_value);
            let mut values = values.join(" -> ");
            if let Some(since) = &changed.since {
                values.push_str(&format!(" (since {})", escape(since)));
            }
            vec![name.clone(), values]
        })
        .collect();
    table(4, &rows)
}

fn heading(entry: &Entry) -> String {
    let role = match (entry.role, &entry.experiment) {
        (Role::Baseline, _) => "baseline".to_owned(),
        (Role::Experiment, None) => "experiment".to_owned(),
        (Role::Experiment, Some(name)) => format!("experiment {}", quoted(name)),
    };
    let mut line = format!(
        "{}  {}  {role}  {}",
        time(entry.started_at),
        escape(&entry.id),
        outcome(&entry.outcome)
    );
    if entry.fingerprint.is_none() {
        line.push_str("  (conditions unknown)");
    }
    line.push('\n');
    if !entry.tags.is_empty() {
        let tags: Vec<_> = entry
            .tags
            .iter()
            .map(|(key, value)| format!("{}={}", escape(key), escape(value)))
            .collect();
        line.push_str(&format!("  tags: {}\n", tags.join(", ")));
    }
    line
}

/// The lines of each sample. Equal measurements are below each other.
fn measurement_lines(samples: &[Entry]) -> Vec<String> {
    let mut lines = vec![[String::new(), String::new(), String::new()]; samples.len()];
    for measurement in &MEASUREMENTS {
        let group = measurement.name.split_once('.').and_then(|(group, field)| {
            let index = GROUPS.iter().position(|name| *name == group)?;
            Some((index + 1, field))
        });
        let (line, label) = group.unwrap_or((0, measurement.name));
        let cells: Vec<_> = samples
            .iter()
            .map(|entry| {
                let reading = &entry.measurements[measurement.name];
                let value = reading.value.map_or_else(
                    || UNKNOWN.to_owned(),
                    |value| amount(measurement.unit, value.0),
                );
                let mark = if reading.incomplete { "*" } else { "" };
                format!("{label} {value}{mark}")
            })
            .collect();
        let width = cells.iter().map(|cell| cell.width()).max().unwrap_or(0);
        for (lines, cell) in lines.iter_mut().zip(cells) {
            lines[line].push_str(&padded(&cell, width + 2));
        }
    }
    lines
        .iter()
        .map(|[general, time, tokens]| {
            let [time_group, token_group] = GROUPS;
            format!(
                "  {}\n  {time_group}: {}\n  {token_group}: {}\n",
                general.trim_end(),
                time.trim_end(),
                tokens.trim_end()
            )
        })
        .collect()
}

fn grading_line(grading: &GradingEntry) -> String {
    let kind = match grading.kind {
        GraderKind::Check => "check",
        GraderKind::Review => "review",
    };
    format!(
        "{kind} {}: {}",
        short_digest(grading.fingerprint.as_str()),
        grading_result(&grading.result)
    )
}
