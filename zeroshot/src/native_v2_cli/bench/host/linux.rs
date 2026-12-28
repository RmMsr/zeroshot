//! Reads the files in which Linux describes the machine.
use super::{Machine, OperatingSystem, text};

#[cfg(target_os = "linux")]
pub(super) fn machine() -> Machine {
    use std::fs::read_to_string;

    let release = read_to_string("/etc/os-release")
        .or_else(|_| read_to_string("/usr/lib/os-release"))
        .unwrap_or_default();
    let processors = read_to_string("/proc/cpuinfo").unwrap_or_default();
    let memory = read_to_string("/proc/meminfo").unwrap_or_default();
    parse(&release, &processors, &memory)
}

pub(super) fn parse(release: &str, processors: &str, memory: &str) -> Machine {
    Machine {
        operating_system: OperatingSystem {
            name: release_field(release, "NAME").unwrap_or_else(|| "Linux".to_owned()),
            version: release_field(release, "VERSION_ID"),
        },
        // Many ARM machines have no such line.
        cpu_model: colon_field(processors, "model name"),
        memory_bytes: colon_field(memory, "MemTotal").and_then(|total| {
            let kibibytes = total.strip_suffix("kB")?.trim().parse::<u64>().ok()?;
            kibibytes.checked_mul(1024)
        }),
    }
}

fn release_field(release: &str, name: &str) -> Option<String> {
    let value = release
        .lines()
        .find_map(|line| line.trim().strip_prefix(name)?.strip_prefix('='))?;
    text(&unquoted(value))
}

/// The file follows the rules of a shell: quotes around a value, and a backslash before each
/// special character inside double quotes.
fn unquoted(value: &str) -> String {
    let inside = |quote| value.strip_prefix(quote)?.strip_suffix(quote);
    if let Some(literal) = inside('\'') {
        return literal.to_owned();
    }
    let mut characters = inside('"').unwrap_or(value).chars();
    let mut plain = String::new();
    while let Some(character) = characters.next() {
        plain.extend(if character == '\\' {
            characters.next()
        } else {
            Some(character)
        });
    }
    plain
}

fn colon_field(contents: &str, name: &str) -> Option<String> {
    contents.lines().find_map(|line| {
        let (field, value) = line.split_once(':')?;
        text(value).filter(|_| field.trim() == name)
    })
}
