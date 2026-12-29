//! Where a benchmark command works: the invoking checkout and the private folders beside it.
use std::path::PathBuf;

use super::super::NativeV2CliError;
use super::super::support::{default_local_state_root, invalid};
use super::{SCENARIO_FOLDER, git};
use crate::native_v2_local::{benchmark_checkouts, validate_workspace_state};

pub(super) struct Place {
    /// The folder in which the user started the command.
    pub(super) directory: PathBuf,
    /// Root of the user's checkout.
    pub(super) root: PathBuf,
    pub(super) state_root: PathBuf,
    /// Parent of the temporary checkouts.
    pub(super) checkouts: PathBuf,
}

impl Place {
    pub(super) async fn find() -> Result<Self, NativeV2CliError> {
        let directory = super::current_directory()?;
        let root = git::checkout_root(&directory).await?;
        let state_root = default_local_state_root()?;
        let checkouts =
            benchmark_checkouts(&state_root).map_err(|error| invalid(&error.to_string()))?;
        for folder in [&state_root, &checkouts] {
            validate_workspace_state(&root, folder).map_err(|error| invalid(&error.to_string()))?;
        }
        Ok(Self {
            directory,
            root,
            state_root,
            checkouts,
        })
    }

    pub(super) fn scenario_file(&self, name: &str) -> PathBuf {
        self.root.join(SCENARIO_FOLDER).join(format!("{name}.json"))
    }
    /// The file of a scenario that a command cannot do without.
    pub(super) fn existing_scenario_file(&self, name: &str) -> Result<PathBuf, NativeV2CliError> {
        let path = self.scenario_file(name);
        if path.exists() {
            return Ok(path);
        }
        Err(invalid(&format!(
            "scenario {name} does not exist: there is no {}; `zeroshot bench list` shows the \
             scenarios of this checkout",
            path.display()
        )))
    }
}
