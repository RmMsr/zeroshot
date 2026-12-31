//! Asks the console of Windows.
use windows_sys::Win32::System::Console::{
    CONSOLE_SCREEN_BUFFER_INFO, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
    GetConsoleScreenBufferInfo, GetStdHandle, STD_OUTPUT_HANDLE, SetConsoleMode,
};

/// The width of the window, not of the buffer behind it.
pub(super) fn width() -> Option<usize> {
    let mut console = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: `console` lives during the call. A handle that is no console makes the call fail.
    let read =
        unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &raw mut console) };
    if read == 0 {
        return None;
    }
    let window = console.srWindow;
    let columns = i32::from(window.Right) - i32::from(window.Left) + 1;
    usize::try_from(columns).ok().filter(|columns| *columns > 0)
}

/// Older consoles print escape sequences as text until a program turns this mode on.
pub(super) fn enable_colour() -> bool {
    let mut mode = 0;
    // SAFETY: `mode` lives during the calls. A handle that is no console makes them fail.
    unsafe {
        let console = GetStdHandle(STD_OUTPUT_HANDLE);
        GetConsoleMode(console, &raw mut mode) != 0
            && SetConsoleMode(console, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}
