//! The graph of one measurement: where a value stands on its scale, and the symbols for it.
use super::line::{Ink, Line};
use crate::native_v2_cli::bench::measurements::{Contrast, Statistics, Unit};

/// Cells on each side of the centre.
const HALF: usize = 24;
const CELLS: usize = 2 * HALF + 1;
const SECOND: f64 = 1_000.0;
const MINUTE: f64 = 60.0 * SECOND;
/// Differences around this one are where the time scale turns from linear to logarithmic.
const TIME_UNIT: f64 = 10.0 * SECOND;
const TIME_LIMIT: f64 = 240.0 * MINUTE;
const RATIO_LIMIT: f64 = 10.0;
/// Keeps a value that is exactly at the end of a scale on it.
const ROUNDING: f64 = 1e-12;

const TIME_LABELS: [(f64, &str); 9] = [
    (-TIME_LIMIT, "-4h"),
    (-30.0 * MINUTE, "-30m"),
    (-5.0 * MINUTE, "-5m"),
    (-MINUTE, "-1m"),
    (0.0, "0"),
    (MINUTE, "+1m"),
    (5.0 * MINUTE, "+5m"),
    (30.0 * MINUTE, "+30m"),
    (TIME_LIMIT, "+4h"),
];
const RATIO_LABELS: [(f64, &str); 7] = [
    (1.0 / RATIO_LIMIT, "÷10"),
    (1.0 / 3.0, "÷3"),
    (1.0 / 2.0, "÷2"),
    (1.0, "same"),
    (2.0, "×2"),
    (3.0, "×3"),
    (RATIO_LIMIT, "×10"),
];

/// Both scales are fixed, so graphs of different comparisons can be compared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Scale {
    /// The absolute difference to the median of the baseline.
    Time,
    /// The ratio to the median of the baseline.
    Ratio,
}

/// The cell of a value. One that is beyond the scale has the last cell on its side.
#[derive(Clone, Copy)]
struct Place {
    cell: usize,
    beyond: bool,
}

impl Scale {
    fn of(unit: Unit) -> Option<Self> {
        match unit {
            Unit::Milliseconds => Some(Self::Time),
            Unit::Tokens | Unit::Usd => Some(Self::Ratio),
            Unit::Count => None,
        }
    }

    fn place(self, value: f64, centre: f64) -> Place {
        let position = match self {
            Self::Time => {
                let difference = value - centre;
                let distance = (difference.abs() / TIME_UNIT).ln_1p();
                distance.copysign(difference) / (TIME_LIMIT / TIME_UNIT).ln_1p()
            }
            Self::Ratio => (value / centre).ln() / RATIO_LIMIT.ln(),
        };
        let steps = (position.clamp(-1.0, 1.0) * HALF as f64).round();
        Place {
            cell: (HALF as f64 + steps) as usize,
            beyond: position.abs() > 1.0 + ROUNDING,
        }
    }

    /// Writes the labels of the axis above a graph that starts at `column`.
    pub(super) fn axis(self, line: Line, column: usize) -> Line {
        let (centre, labels) = match self {
            Self::Time => (0.0, &TIME_LABELS[..]),
            Self::Ratio => (1.0, &RATIO_LABELS[..]),
        };
        labels.iter().fold(line, |line, (value, label)| {
            let start = self.place(*value, centre).cell + column - label.chars().count() / 2;
            line.at(start, Ink::Dim, label)
        })
    }
}

/// The symbols of one row. A space is an empty cell.
#[derive(Clone, Debug)]
pub(super) struct Cells([(Ink, char); CELLS]);

/// The symbols of a side, which tell it apart without colour.
struct Symbols {
    ink: Ink,
    line: char,
    median: char,
    point: char,
}

const BASELINE: Symbols = Symbols {
    ink: Ink::Baseline,
    line: '─',
    median: '○',
    point: '◦',
};
const COMPARED: Symbols = Symbols {
    ink: Ink::Compared,
    line: '━',
    median: '●',
    point: '•',
};

impl Cells {
    /// Whatever is drawn later covers what is there.
    fn new() -> Self {
        let mut cells = [(Ink::Plain, ' '); CELLS];
        cells[HALF] = (Ink::Dim, '│');
        Self(cells)
    }

    fn arrow(&mut self, place: Place, ink: Ink) {
        if place.beyond {
            let arrow = if place.cell < HALF { '◀' } else { '▶' };
            self.0[place.cell] = (ink, arrow);
        }
    }

    pub(super) fn draw(&self, mut line: Line, column: usize) -> Line {
        let mut start = 0;
        for run in self.0.chunk_by(|left, right| left.0 == right.0) {
            // An empty cell between two symbols of one colour starts a new piece as well.
            let mut cell = start;
            for piece in run.split(|(_, symbol)| *symbol == ' ') {
                let text: String = piece.iter().map(|(_, symbol)| symbol).collect();
                line = line.at(column + cell, run[0].0, &text);
                cell += piece.len() + 1;
            }
            start += run.len();
        }
        line
    }
}

pub(super) struct Graph<'a> {
    pub(super) scale: Scale,
    contrast: &'a Contrast,
    /// The medians of the baseline and the compared side.
    centre: f64,
    compared: f64,
}

impl<'a> Graph<'a> {
    /// `None` for a measurement that has numbers only.
    pub(super) fn of(unit: Unit, contrast: &'a Contrast) -> Option<Self> {
        let scale = Scale::of(unit)?;
        let centre = contrast.sides.baseline.median?.0;
        let compared = contrast.sides.compared.median?.0;
        // Nothing is a multiple of zero.
        (scale == Scale::Time || centre > 0.0).then_some(Self {
            scale,
            contrast,
            centre,
            compared,
        })
    }

    pub(super) fn baseline(&self) -> Cells {
        self.side(&self.contrast.sides.baseline, &BASELINE)
    }

    pub(super) fn compared(&self) -> Cells {
        self.side(&self.contrast.sides.compared, &COMPARED)
    }

    fn side(&self, statistics: &Statistics, symbols: &Symbols) -> Cells {
        let place = |value: f64| self.scale.place(value, self.centre);
        let mut cells = Cells::new();
        let known = statistics.range.zip(statistics.majority_range);
        let Some(((range, majority), median)) = known.zip(statistics.median) else {
            return cells;
        };
        let (from, to) = (place(majority.minimum.0), place(majority.maximum.0));
        cells.0[from.cell..=to.cell].fill((symbols.ink, symbols.line));
        for (outermost, end) in [
            (range.minimum, majority.minimum),
            (range.maximum, majority.maximum),
        ] {
            if outermost != end {
                cells.0[place(outermost.0).cell] = (symbols.ink, symbols.point);
            }
        }
        cells.0[place(median.0).cell] = (symbols.ink, symbols.median);
        cells.arrow(place(range.minimum.0), symbols.ink);
        cells.arrow(place(range.maximum.0), symbols.ink);
        cells
    }

    /// A bar from the median of the baseline to that of the compared side.
    pub(super) fn delta(&self) -> Cells {
        let mut cells = Cells::new();
        let end = self.scale.place(self.compared, self.centre);
        let bar = if end.cell < HALF {
            end.cell..HALF
        } else {
            HALF + 1..end.cell + 1
        };
        cells.0[bar].fill((Ink::Plain, '█'));
        cells.arrow(end, Ink::Plain);
        cells
    }
}
