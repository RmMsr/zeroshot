//! The rows of a measurement: each side and the delta, with their numbers and the graph.
use unicode_width::UnicodeWidthStr as _;

use super::graph::{Cells, Graph, Scale};
use super::line::{Ink, Line};
use crate::native_v2_cli::bench::measurements::{Contrast, Range, Statistics, Unit};
use crate::native_v2_cli::bench::text::{UNKNOWN, amount, difference, percent, signed};

pub(super) const NOT_AVAILABLE: &str = "n/a";
const HEADING: &str = "Majority range";
const FULL_HEADING: &str = "(full range)";

/// The column behind the numbers, which end there. It has the mark of an incomplete value.
const NUMBERS_END: usize = 24;
/// The widest number for which no column has to move.
const NUMBER: usize = 12;
/// From the end of the numbers.
const GRAPH: usize = 2;
const RIGHT: usize = 53;
/// Between the axis and the heading, which can therefore start further right than the ranges.
const AXIS_GAP: usize = 3;

/// Where the ranges and the percentage stand. The graph is the same in every layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Layout {
    /// On a line of their own below the row, not in the right column.
    below: bool,
    /// The full range has a line of its own.
    split: bool,
}

impl Layout {
    /// From the widest to the narrowest.
    const ALL: [Self; 4] = [
        Self::new(false, false),
        Self::new(false, true),
        Self::new(true, false),
        Self::new(true, true),
    ];

    const fn new(below: bool, split: bool) -> Self {
        Self { below, split }
    }
}

/// The columns of all measurements of one card.
#[derive(Clone, Copy, Debug)]
pub(super) struct Columns {
    numbers_end: usize,
    layout: Layout,
}

impl Columns {
    /// The widest layout in which every line of `blocks` fits into `width`, or the narrowest one.
    pub(super) fn fitting(width: Option<usize>, blocks: &[&Block]) -> Self {
        let rows = blocks.iter().flat_map(|block| &block.rows);
        let number = rows.map(|row| row.number.width()).max();
        let widened = number.unwrap_or_default().saturating_sub(NUMBER);
        let columns = |layout| Self {
            numbers_end: NUMBERS_END + widened,
            layout,
        };
        let fits = |columns: &Self| {
            let lines = blocks.iter().flat_map(|block| {
                let heading = columns.heading(Line::default(), block.scale());
                heading.into_iter().chain(block.lines(columns))
            });
            width.is_none_or(|width| lines.into_iter().all(|line| line.width() <= width))
        };
        let [layouts @ .., narrowest] = Layout::ALL.map(columns);
        layouts.into_iter().find(fits).unwrap_or(narrowest)
    }

    fn graph(&self) -> usize {
        self.numbers_end + GRAPH
    }

    /// Where the ranges start.
    fn ranges(&self) -> usize {
        if self.layout.below {
            self.graph()
        } else {
            self.numbers_end + RIGHT
        }
    }

    /// The axis, if any, and the heading of the ranges behind `lead`.
    pub(super) fn heading(&self, lead: Line, scale: Option<Scale>) -> Vec<Line> {
        let mut column = self.ranges();
        let mut line = lead;
        if let Some(scale) = scale {
            line = scale.axis(line, self.graph());
            if !self.layout.below {
                column = column.max(line.width() + AXIS_GAP);
            }
        }
        let heading = Right {
            text: HEADING.to_owned(),
            full: Some(FULL_HEADING.to_owned()),
            known: None,
        };
        self.with_right(line, &heading, column)
    }

    /// Adds what stands beside the graph from `column` on, in as many lines as the layout needs.
    fn with_right(&self, mut line: Line, right: &Right, column: usize) -> Vec<Line> {
        let mut texts = vec![right.text.clone()];
        match &right.full {
            Some(full) if self.layout.split => texts.push(full.clone()),
            Some(full) => texts[0].push_str(&format!(" {full}")),
            None => {}
        }
        if let Some(known) = &right.known {
            texts[0].push_str(&format!("  {known}"));
        }
        let mut lines = Vec::new();
        for (index, text) in texts.iter().enumerate() {
            let is_taken = index > 0 || (self.layout.below && line.width() > 0);
            if is_taken && !text.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            line = line.at(column, Ink::Plain, text);
        }
        lines.push(line);
        lines
    }

    /// `number` ends where all numbers end.
    pub(super) fn numbered(&self, label: &str, number: &str) -> Line {
        let start = self.numbers_end.saturating_sub(number.width());
        Line::plain(&format!("  {label}")).at(start, Ink::Plain, number)
    }

    /// Text that belongs to a number and starts where graphs do.
    pub(super) fn beside(&self, line: Line, text: &str) -> Line {
        line.at(self.graph(), Ink::Plain, text)
    }
}

/// What stands beside the graph.
#[derive(Default)]
struct Right {
    /// The majority range or the percentage.
    text: String,
    full: Option<String>,
    /// How many values are known, when some are missing.
    known: Option<String>,
}

impl Right {
    fn of(unit: Unit, statistics: &Statistics) -> Self {
        let Some((range, majority)) = statistics.range.zip(statistics.majority_range) else {
            return Self::default();
        };
        let written = |range: Range| {
            format!(
                "{} - {}{}",
                amount(unit, range.minimum.0),
                amount(unit, range.maximum.0),
                mark(statistics.incomplete)
            )
        };
        let (range, majority) = (written(range), written(majority));
        let all = statistics.values.len();
        Self {
            full: (range != majority).then(|| format!("({range})")),
            text: majority,
            known: (statistics.known < all).then(|| format!("{} of {all} known", statistics.known)),
        }
    }
}

struct Row {
    label: &'static str,
    number: String,
    incomplete: bool,
    cells: Option<Cells>,
    right: Right,
}

impl Row {
    fn side((label, unit): (&'static str, Unit), statistics: &Statistics) -> Self {
        Self {
            label,
            number: statistics
                .median
                .map_or_else(|| UNKNOWN.to_owned(), |median| amount(unit, median.0)),
            incomplete: statistics.incomplete,
            cells: None,
            right: Right::of(unit, statistics),
        }
    }

    fn delta(unit: Unit, contrast: &Contrast) -> Self {
        let sides = &contrast.sides;
        let medians = sides.baseline.median.zip(sides.compared.median);
        let known = contrast.difference.absolute.zip(medians);
        let (number, right) = match known {
            Some((absolute, (baseline, compared))) => {
                let write = |value| difference(unit, value, [baseline.0, compared.0]);
                let relative = contrast.difference.relative_percent.map_or_else(
                    || NOT_AVAILABLE.to_owned(),
                    |relative| signed(relative.0, percent),
                );
                (signed(absolute.0, write), relative)
            }
            None => (NOT_AVAILABLE.to_owned(), String::new()),
        };
        Self {
            label: "delta",
            number,
            incomplete: contrast.difference.incomplete,
            cells: None,
            right: Right {
                text: right,
                ..Right::default()
            },
        }
    }

    fn lines(&self, columns: &Columns) -> Vec<Line> {
        let mut line = columns.numbered(self.label, &self.number).at(
            columns.numbers_end,
            Ink::Plain,
            mark(self.incomplete),
        );
        if let Some(cells) = &self.cells {
            line = cells.draw(line, columns.graph());
        }
        columns.with_right(line, &self.right, columns.ranges())
    }
}

/// One measurement on both sides.
pub(super) struct Block {
    name: &'static str,
    scale: Option<Scale>,
    rows: [Row; 3],
}

impl Block {
    pub(super) fn of((name, unit): (&'static str, Unit), contrast: &Contrast) -> Self {
        let graph = Graph::of(unit, contrast);
        let [baseline, compared] = contrast
            .sides
            .rows()
            .map(|(side, statistics)| Row::side((side, unit), statistics));
        let mut rows = [baseline, compared, Row::delta(unit, contrast)];
        if let Some(graph) = &graph {
            let cells = [graph.baseline(), graph.compared(), graph.delta()];
            for (row, cells) in rows.iter_mut().zip(cells) {
                row.cells = Some(cells);
            }
        }
        Self {
            name,
            scale: graph.map(|graph| graph.scale),
            rows,
        }
    }

    /// `None` when it has numbers only.
    pub(super) fn scale(&self) -> Option<Scale> {
        self.scale
    }

    pub(super) fn lines(&self, columns: &Columns) -> Vec<Line> {
        let rows = self.rows.iter().flat_map(|row| row.lines(columns));
        std::iter::once(Line::plain(self.name))
            .chain(rows)
            .collect()
    }
}

pub(super) fn mark(incomplete: bool) -> &'static str {
    if incomplete { "*" } else { "" }
}
