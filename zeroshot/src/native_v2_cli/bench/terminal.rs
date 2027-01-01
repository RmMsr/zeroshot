//! What stdout can show: how wide a line may be, and whether colour is welcome.
use std::ffi::OsStr;

#[cfg(unix)]
#[path = "terminal/unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "terminal/windows.rs"]
mod platform;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Style {
    /// Columns of the terminal. `None` when there is no terminal or its width is unknown.
    pub(super) width: Option<usize>,
    /// Whether escape sequences for colour may be written.
    pub(super) colour: bool,
}

impl Style {
    /// Anything but a terminal gets plain text of any width.
    pub(super) fn of_stdout(is_terminal: bool) -> Self {
        if !is_terminal {
            return Self::default();
        }
        let set = |name: &str| std::env::var_os(name);
        let welcome = colour_is_welcome(set("NO_COLOR").as_deref(), set("TERM").as_deref());
        Self {
            width: platform::width(),
            colour: welcome && platform::enable_colour(),
        }
    }
}

/// An empty `NO_COLOR` counts as not set.
fn colour_is_welcome(no_color: Option<&OsStr>, term: Option<&OsStr>) -> bool {
    no_color.is_none_or(OsStr::is_empty) && term.is_none_or(|term| term != "dumb")
}

#[cfg(test)]
#[path = "terminal/tests.rs"]
mod tests;
