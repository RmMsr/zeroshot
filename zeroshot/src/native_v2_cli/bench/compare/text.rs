//! The comparison as a card for the terminal.
use unicode_width::UnicodeWidthStr as _;

use super::conditions::{ConditionsContrast, CountedValue};
use super::gradings::{GradedSample, GradingsContrast, Group, Passed, Quality};
use super::line::{Ink, Line};
use super::rows::{Block, Columns};
use super::{Comparison, ListedSample, Mode};
use crate::native_v2_cli::bench::measurements::{Sides, Unit};
use crate::native_v2_cli::bench::sample::Outcome;
use crate::native_v2_cli::bench::terminal::Style;
use crate::native_v2_cli::bench::text::{
    count, escape, grading_result, minute, outcome, part_rows, part_value, percent,
    percentage_points, quoted, signed, table,
};

/// Titles and separators are not longer than this, however wide the terminal is.
const WIDTH: usize = 124;
/// Where the conditions of each side start, unless a cell before them is longer.
const CONDITION_COLUMNS: [usize; 2] = [38, 58];

/// The measurements of one section.
struct Section {
    title: &'static str,
    blocks: Vec<Block>,
}

struct Card {
    lines: Vec<Line>,
    /// Of titles and separators.
    width: usize,
    columns: Columns,
}

impl Comparison {
    pub(super) fn text(&self, style: &Style) -> String {
        let sections = self.sections();
        let findings = self.gradings.iter().flat_map(|gradings| {
            let groups = gradings.groups.iter();
            groups.map(|group| group.quality.blocks())
        });
        let findings: Vec<_> = findings.collect();
        let measured = sections.iter().map(|section| &section.blocks);
        let blocks: Vec<_> = measured.chain(&findings).flatten().collect();
        let mut card = Card {
            lines: Vec::new(),
            width: style.width.map_or(WIDTH, |width| width.min(WIDTH)),
            columns: Columns::fitting(style.width, &blocks),
        };
        card.title(&escape(&self.scenario));
        self.head(&mut card);
        for section in &sections {
            card.title(section.title);
            // The axis is that of the first measurement with a graph.
            let scale = section.blocks.iter().find_map(Block::scale);
            card.lines
                .extend(card.columns.heading(Line::default(), scale));
            card.blocks(&section.blocks);
        }
        card.title("Starting conditions");
        self.conditions.card(&mut card);
        if let Some(gradings) = &self.gradings {
            gradings.card(&mut card, &findings);
        }
        card.title("Notes");
        card.text(&self.all_notes().join("\n"));
        let lines = card.lines.iter();
        lines.map(|line| line.render(style.colour) + "\n").collect()
    }

    fn head(&self, card: &mut Card) {
        let days = match self.window_days {
            1 => "last day".to_owned(),
            days => format!("last {days} days"),
        };
        let selection = match &self.mode {
            Mode::Experiment { name } => [
                format!("latest baseline, {days}"),
                format!("experiment {}", quoted(name)),
            ],
            Mode::Drift => [
                format!("earlier baselines, {days}"),
                "newest baseline sample".to_owned(),
            ],
        };
        let Sides { baseline, compared } = &self.samples;
        let [baseline_selection, compared_selection] = selection;
        card.lines
            .push(Line::default().then(Ink::Baseline, "○ BASELINE"));
        card.side(&baseline_selection, baseline);
        card.lines.push(Line::default());
        card.lines
            .push(Line::default().then(Ink::Compared, "● COMPARED"));
        card.side(&compared_selection, compared);
    }

    /// Measurements that are unknown on both sides are only in a note.
    fn sections(&self) -> Vec<Section> {
        let sections = ["Time", "Tokens and cost", "Counts"].map(|title| {
            let of_section = self.measurements.iter().filter(|measured| {
                !measured.contrast.is_unknown() && section(measured.unit) == title
            });
            let blocks = of_section.map(|measured| {
                Block::of((measured.measurement, measured.unit), &measured.contrast)
            });
            Section {
                title,
                blocks: blocks.collect(),
            }
        });
        let shown = sections.into_iter();
        shown.filter(|section| !section.blocks.is_empty()).collect()
    }
}

fn section(unit: Unit) -> &'static str {
    match unit {
        Unit::Milliseconds => "Time",
        Unit::Tokens | Unit::Usd => "Tokens and cost",
        Unit::Count => "Counts",
    }
}

impl Card {
    fn title(&mut self, title: &str) {
        let line = Line::default()
            .then(Ink::Dim, "── ")
            .then(Ink::Plain, title);
        let start = line.width() + 1;
        let rest = "─".repeat(self.width.saturating_sub(start));
        self.lines.push(line.at(start, Ink::Dim, &rest));
    }

    /// Text that has its own columns.
    fn text(&mut self, text: &str) {
        self.lines.extend(text.lines().map(Line::plain));
    }

    /// Completes the last line and lists the samples below it.
    fn side(&mut self, selection: &str, samples: &[ListedSample]) {
        let failed = samples
            .iter()
            .filter(|sample| matches!(sample.outcome, Outcome::Failed { .. }))
            .count();
        let mut text = format!(
            "  {selection} · {}, {} succeeded",
            count(samples.len(), "sample"),
            samples.len() - failed
        );
        if failed > 0 {
            text.push_str(&format!(", {failed} failed"));
        }
        if let Some(line) = self.lines.pop() {
            self.lines.push(line.then(Ink::Plain, &text));
        }
        let rows: Vec<_> = samples
            .iter()
            .map(|sample| {
                vec![
                    minute(sample.started_at),
                    escape(&sample.id),
                    outcome(&sample.outcome),
                ]
            })
            .collect();
        self.text(&table(2, &rows));
    }

    fn blocks(&mut self, blocks: &[Block]) {
        for (index, block) in blocks.iter().enumerate() {
            if index > 0 {
                let separator = "┄".repeat(self.width);
                self.lines.push(Line::default().then(Ink::Dim, &separator));
            }
            self.lines.extend(block.lines(&self.columns));
        }
    }
}

impl ConditionsContrast {
    /// Only what certainly differs. The notes name what may differ.
    fn card(&self, card: &mut Card) {
        if self.differences.is_empty() {
            card.text(if self.all_equal() {
                "nothing differs: conditions, tags and host are equal"
            } else {
                "no known difference, but not everything is known"
            });
            return;
        }
        let mut rows = vec![["", "baseline", "compared"].map(str::to_owned)];
        let differences = part_rows(&self.differences, &self.efforts);
        rows.extend(differences.into_iter().map(|(name, contrast)| {
            let Sides { baseline, compared } = contrast.values.map(|values| counted(values));
            [name, baseline, compared]
        }));
        let widest = |column: usize| {
            let cells = rows.iter().map(|row| row[column].width());
            cells.max().unwrap_or_default() + 2
        };
        let baseline = CONDITION_COLUMNS[0].max(widest(0));
        let compared = CONDITION_COLUMNS[1].max(baseline + widest(1));
        card.lines.extend(rows.iter().map(|[name, left, right]| {
            Line::plain(name)
                .at(baseline, Ink::Plain, left)
                .at(compared, Ink::Plain, right)
        }));
    }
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
    /// `findings` has the measurement rows of each group.
    fn card(&self, card: &mut Card, findings: &[Vec<Block>]) {
        if self.groups.is_empty() && self.not_compared.is_empty() {
            return;
        }
        card.title("Gradings");
        for (index, (group, findings)) in self.groups.iter().zip(findings).enumerate() {
            if index > 0 {
                card.lines.push(Line::default());
            }
            group.card(card, findings);
        }
        for (index, one_sided) in self.not_compared.iter().enumerate() {
            if index > 0 || !self.groups.is_empty() {
                card.lines.push(Line::default());
            }
            card.text(&format!(
                "not compared, because only one side has results: {}\n{}",
                one_sided.configuration.text(),
                results(&one_sided.samples)
            ));
        }
    }
}

impl Group {
    fn card(&self, card: &mut Card, findings: &[Block]) {
        let name = Line::plain(&self.configuration.text());
        match &self.quality {
            Quality::Findings(_) => {
                card.lines.extend(card.columns.heading(name, None));
                card.blocks(findings);
            }
            Quality::Passed(passed) => {
                card.lines.push(name);
                card.lines.extend(passed.lines(&card.columns));
            }
        }
        card.text(&format!("results\n{}", results(&self.samples)));
    }
}

impl Quality {
    fn blocks(&self) -> Vec<Block> {
        match self {
            Self::Findings(findings) => {
                let rows = findings.rows().into_iter();
                rows.map(|(severity, contrast)| Block::of((severity, Unit::Count), contrast))
                    .collect()
            }
            Self::Passed(_) => Vec::new(),
        }
    }
}

impl Passed {
    fn lines(&self, columns: &Columns) -> Vec<Line> {
        let mut lines = vec![columns.beside(columns.numbered("passed", "mean"), "per sample")];
        lines.extend(self.sides.rows().into_iter().map(|(side, share)| {
            let values = share.percent_values.iter().map(|value| percent(value.0));
            let line = columns.numbered(side, &percent(share.mean_percent.0));
            columns.beside(line, &values.collect::<Vec<_>>().join(", "))
        }));
        let difference = signed(self.difference_percentage_points.0, percentage_points);
        // The number stands below the others, and its unit follows.
        let (number, unit) = difference.split_once(' ').unwrap_or((&difference, ""));
        let line = columns.numbered("delta", number);
        lines.push(line.then(Ink::Plain, &format!(" {unit}")));
        lines
    }
}

/// Every single result.
fn results(samples: &Sides<Vec<GradedSample>>) -> String {
    let mut rows = Vec::new();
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
    table(2, &rows)
}
