//! Starting conditions of a run that only its controller knows.
//!
//! The harness versions and the lessons can change right after the run started. The controller
//! therefore records what it really used, before it becomes ready.
use openengine_cluster_protocol::Sha256Digest;
use serde::{Deserialize, Serialize};

use super::super::{PortableControllerError, PortableControllerPaths};
use super::{read_bounded_regular_file, replace_private_file};
use crate::native_v2_local::HarnessVersions;

const MAX_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ControllerConditions {
    /// Leaves out a harness whose version is unknown.
    pub harness_versions: HarnessVersions,
    /// Identity of the lessons that the run reads, or `None` when Active Memory is unavailable.
    pub lessons_digest: Option<Sha256Digest>,
}

impl ControllerConditions {
    pub(super) fn record(
        &self,
        paths: &PortableControllerPaths,
    ) -> Result<(), PortableControllerError> {
        let bytes = serde_json::to_vec(self).map_err(|_| PortableControllerError::Bootstrap)?;
        replace_private_file(paths.storage(), &paths.conditions(), &bytes)
    }

    /// `None` when the file is missing, unreadable or invalid.
    pub(crate) fn read(paths: &PortableControllerPaths) -> Option<Self> {
        let bytes = read_bounded_regular_file(&paths.conditions(), MAX_BYTES).ok()?;
        openengine_cluster_protocol::bounded_json_from_slice(&bytes).ok()
    }
}

#[cfg(test)]
#[path = "conditions/tests.rs"]
mod tests;
