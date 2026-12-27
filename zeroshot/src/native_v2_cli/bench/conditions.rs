//! The conditions under which a measured run started.
use openengine_cluster_protocol::Sha256Digest;
use serde::{Deserialize, Serialize};

use super::super::NativeV2CliError;
use super::delivery::DeliveryLevel;
use super::digest::sorted_digest;

/// Nothing in here may differ between two runs under equal conditions, because all of it is part of
/// the fingerprint.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Conditions {
    /// The requested level. What was really delivered is a result and belongs to the sample.
    delivery: DeliveryLevel,
}

impl Conditions {
    /// Everything that is fixed before the run starts.
    pub(super) fn planned(delivery: DeliveryLevel) -> Self {
        Self { delivery }
    }

    /// Two runs under equal conditions have the same fingerprint.
    pub(super) fn fingerprint(&self) -> Result<Sha256Digest, NativeV2CliError> {
        sorted_digest(self)
    }
}

#[cfg(test)]
#[path = "conditions/tests.rs"]
mod tests;
