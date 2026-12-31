//! The comparison for the terminal.
use super::conditions::{ConditionsContrast, CountedValue, PartContrast};
use super::gradings::{Configuration, GradedSample, GradingsContrast, Group, Passed, Quality};
use super::{Comparison, ListedSample, Mode, OutcomeContrast, Outcomes};
use crate::native_v2_cli::bench::grading::GraderKind;
use crate::native_v2_cli::bench::measurements::{Contrast, Sides, Statistics, Unit};
use crate::native_v2_cli::bench::text::{
    INCOMPLETE, UNCERTAIN, UNKNOWN, amount, count, escape, grading_result, outcome, part_rows,
    part_value, percent, percentage_points, quoted, short_digest, signed, table, time,
};

const NOT_AVAILABLE: &str = "n/a";

type Rows = Vec<Vec<String>>;

impl Comparison {
    pub(super) fn text(&self) -> String {
        let mut text = self.head();
        for warning in &self.warnings {
            text.push_str(&format!("\nWarning: {warning}"));
        }
        for note in &self.notes {
            text.push_str(&format!("\nNote: {note}"));
        }
        text.push_str(&format!("\n\nOutcome\n{}", self.outcome.text()));
        text.push_str(&format!("\nMeasurements\n{}", self.measurements()));
        text.push_str(&format!("\n{}", self.conditions.text()));
        if let Some(gradings) = &self.gradings {
            text.push_str(&format!("\n{}", gradings.text()));
        }
        text
    }

    fn head(&self) -> String {
        let days = count(
            usize::try_from(self.window_days).unwrap_or(usize::MAX),
            "day",
        );
        let subject = match &self.mode {
            Mode::Experiment { name } => format!("experiment {}", quoted(name)),
            Mode::Drift => "drift of the newest baseline sample".to_owned(),
        };
        let Sides { baseline, compared } = &self.samples;
        format!(
            "Scenario {}: {subject}\n\nBaseline: {} within {days}\n{}\nCompared: {}\n{}",
            self.scenario,
            count(baseline.len(), "sample"),
            listed(baseline),
            count(compared.len(), "sample"),
            listed(compared)
        )
    }

    fn measurements(&self) -> String {
        let mut rows = vec![header(&[
            "",
            "",
            "median",
            "range",
            "known",
            "single values",
        ])];
        let (mut unknown, mut incomplete) = (Vec::new(), false);
        for measured in &self.measurements {
            if measured.contrast.is_unknown() {
                unknown.push(measured.measurement);
                continue;
            }
            let sides = &measured.contrast.sides;
            incomplete |= sides.baseline.incomplete || sides.compared.incomplete;
            let named = (measured.measurement, measured.unit);
            rows.extend(contrast_rows(named, &measured.contrast));
        }
        let mut text = table(2, &rows);
        if !unknown.is_empty() {
            text.push_str(&format!(
                "  {UNKNOWN} on both sides: {}\n",
                unknown.join(", ")
            ));
        }
        if incomplete {
            text.push_str(&format!("  {INCOMPLETE}\n"));
        }
        text
    }
}

fn header(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|cell| cell.to_uppercase()).collect()
}

fn listed(samples: &[ListedSample]) -> String {
    let rows: Rows = samples
        .iter()
        .map(|sample| {
            vec![
                time(sample.started_at),
                escape(&sample.id),
                outcome(&sample.outcome),
            ]
        })
        .collect();
    table(2, &rows)
}

impl OutcomeContrast {
    fn text(&self) -> String {
        let mut rows: Rows = self
            .sides
            .rows()
            .into_iter()
            .map(|(side, outcomes)| vec![side.to_owned(), outcomes.text()])
            .collect();
        rows.push(vec![
            "difference".to_owned(),
            signed(self.difference_percentage_points.0, percentage_points),
        ]);
        table(2, &rows)
    }
}

impl Outcomes {
    fn text(&self) -> String {
        let mut text = format!(
            "{} of {} succeeded ({})",
            self.succeeded,
            self.samples,
            percent(self.success_percent.0)
        );
        let failures: Vec<_> = self
            .failures
            .iter()
            .map(|failure| format!("{} ({})", escape(&failure.reason), failure.samples))
            .collect();
        if !failures.is_empty() {
            text.push_str(&format!("; failed: {}", failures.join(", ")));
        }
        text
    }
}

/// One line for each side and one for the difference.
fn contrast_rows((name, unit): (&str, Unit), contrast: &Contrast) -> Rows {
    let mut rows: Rows = contrast
        .sides
        .rows()
        .into_iter()
        .map(|(side, statistics)| statistics_row((side, unit), statistics))
        .collect();
    let difference = &contrast.difference;
    let relative = difference.relative_percent.map_or_else(
        || NOT_AVAILABLE.to_owned(),
        |relative| signed(relative.0, percent),
    );
    let text = match difference.absolute {
        Some(absolute) => format!(
            "{}{} ({relative})",
            signed(absolute.0, |value| amount(unit, value)),
            mark(difference.incomplete)
        ),
        None => NOT_AVAILABLE.to_owned(),
    };
    rows.push(vec![String::new(), "difference".to_owned(), text]);
    if let Some(cell) = rows.first_mut().and_then(|row| row.first_mut()) {
        name.clone_into(cell);
    }
    rows
}

fn statistics_row((side, unit): (&str, Unit), statistics: &Statistics) -> Vec<String> {
    let known = |value: f64| amount(unit, value);
    let incomplete = mark(statistics.incomplete);
    let values: Vec<_> = statistics
        .values
        .iter()
        .zip(&statistics.incomplete_values)
        .map(|(value, incomplete)| match value {
            Some(value) => format!("{}{}", known(value.0), mark(*incomplete)),
            None => UNKNOWN.to_owned(),
        })
        .collect();
    vec![
        String::new(),
        side.to_owned(),
        statistics.median.map_or_else(
            || UNKNOWN.to_owned(),
            |median| format!("{}{incomplete}", known(median.0)),
        ),
        statistics.range.map_or_else(
            || UNKNOWN.to_owned(),
            |range| {
                format!(
                    "{} - {}{incomplete}",
                    known(range.minimum.0),
                    known(range.maximum.0)
                )
            },
        ),
        format!("{} of {}", statistics.known, statistics.values.len()),
        values.join(", "),
    ]
}

fn mark(incomplete: bool) -> &'static str {
    if incomplete { "*" } else { "" }
}

impl ConditionsContrast {
    fn text(&self) -> String {
        const TITLE: &str = "Starting conditions";
        if self.all_equal() {
            return format!("{TITLE}\n  nothing differs: conditions, tags and host are equal\n");
        }
        let mut text = format!("{TITLE}\n");
        if self.differences.is_empty() {
            text.push_str("  no known difference, but not everything is known\n");
        }
        let unconfirmed = format!("cannot be confirmed as equal, because {UNCERTAIN}");
        for (parts, heading) in [
            (&self.differences, "different"),
            (&self.unconfirmed, &unconfirmed),
        ] {
            text.push_str(&part_tables(&part_rows(parts, &self.efforts), heading));
        }
        for (side, ids) in self.unknown_samples.named() {
            if !ids.is_empty() {
                let ids: Vec<_> = ids.iter().map(|id| escape(id)).collect();
                text.push_str(&format!(
                    "  conditions unknown for {} of {side}: {}\n",
                    count(ids.len(), "sample"),
                    ids.join(", ")
                ));
            }
        }
        text
    }
}

/// Tags and the host come after the parts of the fingerprint.
fn part_tables(parts: &[(String, &PartContrast)], heading: &str) -> String {
    let mut text = String::new();
    for (in_fingerprint, origin) in [
        (true, ""),
        (false, " (tags and host, not part of the fingerprint)"),
    ] {
        let mut rows = vec![header(&["part", "baseline", "compared"])];
        let listed = parts
            .iter()
            .filter(|(_, contrast)| contrast.in_fingerprint == in_fingerprint);
        rows.extend(listed.map(|(name, contrast)| {
            let Sides { baseline, compared } = contrast.values.map(|values| counted(values));
            vec![name.clone(), baseline, compared]
        }));
        if rows.len() > 1 {
            text.push_str(&format!("  {heading}{origin}\n{}", table(4, &rows)));
        }
    }
    text
}

fn counted(values: &[CountedValue]) -> String {
    let all: usize = values.iter().map(|counted| counted.samples).sum();
    let values: Vec<_> = values
        .iter()
        .map(|counted| {
            let value = part_value(&counted.value);
            if counted.samples == all {
                value
            } else {
                format!("{value} ({} of {all})", counted.samples)
            }
        })
        .collect();
    values.join(", ")
}

impl GradingsContrast {
    fn text(&self) -> String {
        let mut text = "Gradings (each compared only with those of the same grader)\n".to_owned();
        for group in &self.groups {
            text.push_str(&group.text());
        }
        for one_sided in &self.not_compared {
            text.push_str(&format!(
                "  not compared, because only one side has results: {}\n{}",
                one_sided.configuration.text(),
                results(&one_sided.samples)
            ));
        }
        for (side, ids) in self.samples_without_result.named() {
            if !ids.is_empty() {
                let ids: Vec<_> = ids.iter().map(|id| escape(id)).collect();
                text.push_str(&format!(
                    "  not compared, because {} of {side} without a grading result: {}\n",
                    count(ids.len(), "sample"),
                    ids.join(", ")
                ));
            }
        }
        if let Some(hint) = self.hint {
            text.push_str(&format!("  {hint}\n"));
        }
        text
    }
}

impl Configuration {
    fn text(&self) -> String {
        let kind = match self.kind {
            GraderKind::Check => "check",
            GraderKind::Review => "review",
        };
        let mut text = format!("{kind} {}", short_digest(self.fingerprint.as_str()));
        if let Some(command) = &self.command {
            let arguments: Vec<_> = command.as_slice().iter().map(|it| quoted(it)).collect();
            text.push_str(&format!("  [{}]", arguments.join(", ")));
        }
        text
    }
}

impl Group {
    fn text(&self) -> String {
        let mut text = format!("  {}\n", self.configuration.text());
        for warning in &self.warnings {
            text.push_str(&format!("    Warning: {warning}\n"));
        }
        let unknown = &self.configuration.unknown_parts;
        if !unknown.is_empty() {
            let unknown: Vec<_> = unknown.iter().map(|part| escape(part)).collect();
            text.push_str(&format!(
                "    cannot be confirmed as equal, because the value is unknown: {}\n",
                unknown.join(", ")
            ));
        }
        let efforts = part_rows(
            &self.configuration.unconfirmed_efforts,
            &self.configuration.efforts,
        );
        if !efforts.is_empty() {
            let efforts = efforts
                .iter()
                .map(|(name, effort)| format!("{name} is {}", part_value(&effort.value)));
            text.push_str(&format!(
                "    cannot be confirmed as equal: {}\n",
                efforts.collect::<Vec<_>>().join(", ")
            ));
        }
        match &self.quality {
            Quality::Findings(findings) => {
                let mut rows = vec![header(&[
                    "findings",
                    "",
                    "median",
                    "range",
                    "known",
                    "per sample",
                ])];
                for (severity, contrast) in findings.rows() {
                    rows.extend(contrast_rows((severity, Unit::Count), contrast));
                }
                text.push_str(&table(4, &rows));
            }
            Quality::Passed(passed) => text.push_str(&passed.text()),
        }
        text.push_str(&results(&self.samples));
        text
    }
}

impl Passed {
    fn text(&self) -> String {
        let mut rows = vec![header(&["passed", "mean", "per sample"])];
        rows.extend(self.sides.rows().into_iter().map(|(side, share)| {
            let values: Vec<_> = share
                .percent_values
                .iter()
                .map(|value| percent(value.0))
                .collect();
            vec![
                side.to_owned(),
                percent(share.mean_percent.0),
                values.join(", "),
            ]
        }));
        rows.push(vec![
            "difference".to_owned(),
            signed(self.difference_percentage_points.0, percentage_points),
        ]);
        table(4, &rows)
    }
}

/// Every single result.
fn results(samples: &Sides<Vec<GradedSample>>) -> String {
    let mut rows = Rows::new();
    for (side, samples) in samples.rows() {
        for sample in samples {
            let results: Vec<_> = sample
                .results
                .iter()
                .map(|stored| grading_result(&stored.result))
                .collect();
            rows.push(vec![
                side.to_owned(),
                escape(&sample.id),
                results.join("; "),
            ]);
        }
    }
    table(4, &rows)
}
