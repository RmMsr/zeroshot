//! Reads the registry and the memory status of Windows.
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::core::{PCWSTR, w};

use super::{Machine, OperatingSystem, text};

pub(super) fn machine() -> Machine {
    Machine {
        operating_system: OperatingSystem {
            name: "Windows".to_owned(),
            // `ProductName` still says Windows 10 on Windows 11. The build number tells them apart.
            version: registry_text(
                w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
                w!("CurrentBuildNumber"),
            ),
        },
        cpu_model: registry_text(
            w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
            w!("ProcessorNameString"),
        ),
        memory_bytes: memory_bytes(),
    }
}

fn registry_text(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut value = [0_u16; 256];
    let mut length = u32::try_from(size_of_val(&value)).ok()?;
    // SAFETY: `key` and `name` are static strings that end with NUL, and `value` has room for
    // `length` bytes and lives during the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            name,
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &raw mut length,
        )
    };
    if status != 0 {
        return None;
    }
    let units = usize::try_from(length).ok()? / size_of::<u16>();
    text(&String::from_utf16(value.get(..units)?).ok()?)
}

fn memory_bytes() -> Option<u64> {
    let mut memory = MEMORYSTATUSEX {
        dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).ok()?,
        ..Default::default()
    };
    // SAFETY: `memory` states its own size and lives during the call.
    let read = unsafe { GlobalMemoryStatusEx(&raw mut memory) };
    (read != 0).then_some(memory.ullTotalPhys)
}
