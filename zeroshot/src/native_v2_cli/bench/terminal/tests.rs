use super::*;

#[test]
fn colour_is_refused_by_no_color_and_a_dumb_terminal() {
    for (no_color, term, welcome) in [
        (None, None, true),
        (None, Some("xterm-256color"), true),
        (Some(""), Some("xterm"), true),
        (Some("1"), Some("xterm"), false),
        (Some("0"), None, false),
        (None, Some("dumb"), false),
    ] {
        assert_eq!(
            colour_is_welcome(no_color.map(OsStr::new), term.map(OsStr::new)),
            welcome,
            "{no_color:?} {term:?}"
        );
    }
}

#[test]
fn output_that_is_no_terminal_has_neither_width_nor_colour() {
    let plain = Style {
        width: None,
        colour: false,
    };
    assert_eq!(Style::of_stdout(false), plain);
}

/// The output of a test may be a terminal or not. Either way the system is asked, and the answer is
/// usable.
#[test]
fn the_platform_answers_with_a_usable_width() {
    assert_ne!(platform::width(), Some(0));
    let _ = platform::enable_colour();
}

#[cfg(unix)]
#[test]
fn the_width_is_the_one_of_the_terminal() {
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
    use std::ptr::null_mut;

    for (columns, expected) in [(100, Some(100)), (0, None)] {
        let mut size = libc::winsize {
            ws_row: 24,
            ws_col: columns,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let (mut controller, mut terminal) = (-1, -1);
        // SAFETY: Both descriptors and `size` live during the call, and the name and the modes of
        // the terminal may be left out.
        let status = unsafe {
            libc::openpty(
                &raw mut controller,
                &raw mut terminal,
                null_mut(),
                null_mut(),
                &raw mut size,
            )
        };
        assert_eq!(status, 0);
        // SAFETY: `openpty` succeeded, so both descriptors are open and belong to nobody else.
        let (_controller, terminal) = unsafe {
            (
                OwnedFd::from_raw_fd(controller),
                OwnedFd::from_raw_fd(terminal),
            )
        };
        assert_eq!(platform::width_of(terminal.as_raw_fd()), expected);
    }
    let file = tempfile::tempfile().expect("temporary file");
    assert_eq!(platform::width_of(file.as_raw_fd()), None);
}
