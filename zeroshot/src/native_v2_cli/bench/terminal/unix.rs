//! Asks the terminal driver.
use std::os::fd::RawFd;

pub(super) fn width() -> Option<usize> {
    width_of(libc::STDOUT_FILENO)
}

pub(super) fn width_of(terminal: RawFd) -> Option<usize> {
    let mut size = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ writes one `winsize` to `size`, which lives during the call. Any descriptor
    // that is no terminal makes the call fail.
    let status = unsafe { libc::ioctl(terminal, libc::TIOCGWINSZ, &raw mut size) };
    (status == 0 && size.ws_col > 0).then(|| usize::from(size.ws_col))
}

/// Every terminal here understands the escape sequences, unless `TERM` says otherwise.
pub(super) fn enable_colour() -> bool {
    true
}
