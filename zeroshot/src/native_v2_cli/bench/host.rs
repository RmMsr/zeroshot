//! The machine of a measured run. It is no condition of the run and stays out of the fingerprint.
use std::io::{self, Read as _, Write as _};
use std::path::Path;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::sample::FOLDER;
use crate::execution::platform::{FileAccess, private_directory, private_file};

#[cfg(any(target_os = "linux", test))]
#[path = "host/linux.rs"]
mod linux;
#[cfg(target_os = "macos")]
#[path = "host/macos.rs"]
mod macos;
#[cfg(windows)]
#[path = "host/windows.rs"]
mod windows;

#[cfg(target_os = "linux")]
use linux::machine;
#[cfg(target_os = "macos")]
use macos::machine;
#[cfg(windows)]
use windows::machine;

/// The dot keeps the file from taking the place of a scenario folder.
const ID_FILE: &str = "host.id";
const MAX_ID_BYTES: u64 = 64;

/// Null means unknown. The host name is left out on purpose.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Host {
    /// Random, and the same for all samples in one state folder.
    id: Option<String>,
    operating_system: OperatingSystem,
    cpu_model: Option<String>,
    cores: Option<u64>,
    memory_bytes: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct OperatingSystem {
    name: String,
    version: Option<String>,
}

/// What each platform module reads in its own way.
struct Machine {
    operating_system: OperatingSystem,
    cpu_model: Option<String>,
    memory_bytes: Option<u64>,
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn machine() -> Machine {
    Machine {
        operating_system: OperatingSystem {
            name: std::env::consts::OS.to_owned(),
            version: None,
        },
        cpu_model: None,
        memory_bytes: None,
    }
}

impl Host {
    pub(super) fn describe(state_root: &Path) -> Self {
        let machine = machine();
        Self {
            id: host_id(&state_root.join(FOLDER))
                .ok()
                .map(|id| id.to_string()),
            operating_system: machine.operating_system,
            cpu_model: machine.cpu_model,
            cores: std::thread::available_parallelism()
                .ok()
                .and_then(|cores| u64::try_from(cores.get()).ok()),
            memory_bytes: machine.memory_bytes,
        }
    }

    /// The fields of a host about which nothing is known, for samples from before it was recorded.
    pub(super) fn unrecorded() -> Self {
        Self {
            id: None,
            operating_system: OperatingSystem {
                name: String::new(),
                version: None,
            },
            cpu_model: None,
            cores: None,
            memory_bytes: None,
        }
    }
}

/// The ID in `folder`, which the first call creates.
fn host_id(folder: &Path) -> io::Result<Uuid> {
    let path = folder.join(ID_FILE);
    match read_id(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        read => return read,
    }
    private_directory(folder)?;
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(io::Error::other)?;
    let id = uuid::Builder::from_random_bytes(random).into_uuid();
    let temporary = folder.join(format!("{ID_FILE}.{id}.tmp"));
    let mut file = private_file(&temporary, FileAccess::CreateNew)?;
    let temporary = tempfile::TempPath::try_from_path(temporary)?;
    file.write_all(format!("{id}\n").as_bytes())?;
    file.sync_all()?;
    drop(file);
    // Of several first runs at the same time one creates the file, and all of them use its ID.
    match temporary.persist_noclobber(&path) {
        Err(error) if error.error.kind() != io::ErrorKind::AlreadyExists => Err(error.error),
        _ => read_id(&path),
    }
}

fn read_id(path: &Path) -> io::Result<Uuid> {
    let mut text = String::new();
    private_file(path, FileAccess::Read)?
        .take(MAX_ID_BYTES)
        .read_to_string(&mut text)?;
    Uuid::parse_str(text.trim()).map_err(io::Error::other)
}

/// A readable value, or nothing when the system gave an empty one.
fn text(value: &str) -> Option<String> {
    let value =
        value.trim_matches(|character: char| character == '\0' || character.is_whitespace());
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
#[path = "host/tests.rs"]
mod tests;
