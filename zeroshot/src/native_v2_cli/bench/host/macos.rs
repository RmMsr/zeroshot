//! Asks the macOS kernel for named values.
use std::ffi::CStr;

use super::{Machine, OperatingSystem, text};

pub(super) fn machine() -> Machine {
    Machine {
        operating_system: OperatingSystem {
            name: "macOS".to_owned(),
            version: string(c"kern.osproductversion"),
        },
        cpu_model: string(c"machdep.cpu.brand_string"),
        memory_bytes: value(c"hw.memsize")
            .and_then(|bytes| bytes.try_into().ok())
            .map(u64::from_ne_bytes),
    }
}

fn string(name: &CStr) -> Option<String> {
    text(&String::from_utf8(value(name)?).ok()?)
}

fn value(name: &CStr) -> Option<Vec<u8>> {
    let mut value = vec![0_u8; 256];
    let mut length = value.len();
    // SAFETY: `name` ends with NUL, `value` has room for `length` bytes, both live during the call,
    // and no new value is set.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &raw mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    value.truncate(length);
    (status == 0).then_some(value)
}
