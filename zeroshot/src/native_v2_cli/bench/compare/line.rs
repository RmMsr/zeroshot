//! The lines of the card. Colour is added at the very end, so it never moves a column.
use unicode_width::UnicodeWidthStr as _;

/// What a piece of text stands for. No colour rates a change as good or bad.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Ink {
    Plain,
    /// Lines and axes.
    Dim,
    Baseline,
    Compared,
}

impl Ink {
    fn code(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Dim => Some("2"),
            Self::Baseline => Some("36"),
            Self::Compared => Some("35"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Line {
    parts: Vec<(Ink, String)>,
    width: usize,
}

impl Line {
    pub(super) fn plain(text: &str) -> Self {
        Self::default().then(Ink::Plain, text)
    }

    pub(super) fn then(mut self, ink: Ink, text: &str) -> Self {
        if !text.is_empty() {
            self.width += text.width();
            self.parts.push((ink, text.to_owned()));
        }
        self
    }

    /// Continues at `column`, or directly behind the last character when that is further right.
    pub(super) fn at(self, column: usize, ink: Ink, text: &str) -> Self {
        if text.is_empty() {
            return self;
        }
        let gap = " ".repeat(column.saturating_sub(self.width));
        self.then(Ink::Plain, &gap).then(ink, text)
    }

    pub(super) fn width(&self) -> usize {
        self.width
    }

    pub(super) fn render(&self, colour: bool) -> String {
        let parts = self.parts.iter().map(|(ink, text)| match ink.code() {
            Some(code) if colour => format!("\u{1b}[{code}m{text}\u{1b}[0m"),
            _ => text.clone(),
        });
        parts.collect()
    }
}
