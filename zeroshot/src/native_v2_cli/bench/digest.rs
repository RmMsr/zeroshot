//! The digest that makes parts of scenarios and samples comparable.
use openengine_cluster_protocol::Sha256Digest;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::super::NativeV2CliError;

/// SHA-256 over compact JSON with sorted keys. Stored samples are compared by it, so its result for
/// the same value must never change.
pub(super) fn sorted_digest(value: &impl Serialize) -> Result<Sha256Digest, NativeV2CliError> {
    // `Value` keeps the keys of every object sorted.
    let value = serde_json::to_value(value)?;
    let digest = Sha256::digest(serde_json::to_vec(&value)?);
    Sha256Digest::new(format!("{digest:x}"))
        .map_err(|error| NativeV2CliError::Local(error.to_string()))
}
