use std::collections::BTreeSet;

use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
use serde_json::json;

use super::*;

const LEVELS: [(DeliveryLevel, &str); 3] = [
    (DeliveryLevel::Local, "local"),
    (DeliveryLevel::Pushed, "pushed"),
    (DeliveryLevel::PullRequest, "pull_request"),
];

#[test]
fn every_delivery_level_has_its_name_and_a_fingerprint_of_its_own() {
    let mut fingerprints = BTreeSet::new();
    for (level, name) in LEVELS {
        let conditions = Conditions::planned(level);
        let stored = serde_json::to_value(&conditions).assert_value();
        assert_eq!(stored, json!({"delivery": name}));
        let read: Conditions = serde_json::from_value(stored).assert_value();
        assert_eq!(read, conditions);
        let fingerprint = conditions.fingerprint().assert_value();
        assert_eq!(read.fingerprint().assert_value(), fingerprint);
        fingerprints.insert(fingerprint.as_str().to_owned());
    }
    assert_eq!(fingerprints.len(), LEVELS.len());
}

/// Stored samples are compared by it, so this value must never change.
#[test]
fn the_fingerprint_is_the_digest_of_the_stored_conditions() {
    let fingerprint = Conditions::planned(DeliveryLevel::Local)
        .fingerprint()
        .assert_value();
    assert_eq!(
        fingerprint.as_str(),
        "2000d9dd9568ae401000c671e535faa3fb25bcd2e8feb638c63b8e88abf9c80f"
    );
}

#[test]
fn unknown_conditions_are_rejected() {
    let stored = json!({"delivery": "local", "surprise": 1});
    let error = serde_json::from_value::<Conditions>(stored).assert_error();
    assert!(error.to_string().contains("surprise"), "{error}");
}
