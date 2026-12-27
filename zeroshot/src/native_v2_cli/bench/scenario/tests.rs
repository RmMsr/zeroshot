use openengine_cluster_testkit::assertions::AssertValue as _;
use sha2::{Digest as _, Sha256};

use super::*;

const TASK: &str = r#""schema": "zeroshot.benchmark-scenario/v1",
    "startCommit": "8d1f0c7be2a94356f1d20c9b7a4e6835d0c1f2ab""#;

fn digest(fields: &str) -> String {
    let scenario: Scenario = serde_json::from_str(&format!("{{{TASK}, {fields}}}")).assert_value();
    scenario.digest().assert_value().as_str().to_owned()
}

#[test]
fn the_digest_identifies_the_task_and_not_how_it_is_solved() {
    let task = digest(r#""input": {"a": 1, "b": {"c": 2, "d": 3}}"#);
    for same in [
        r#""input": {"b": {"d": 3, "c": 2}, "a": 1}"#,
        r#""graph": "g.json", "runtimePlan": "r.json", "input": {"a": 1, "b": {"c": 2, "d": 3}}"#,
        r#""profile": "fast", "input": {"a": 1, "b": {"c": 2, "d": 3}}"#,
    ] {
        assert_eq!(digest(same), task, "{same}");
    }
    let commit = "3f9c2ab4d5e60718293a4b5c6d7e8f9012345678";
    for other in [
        r#""input": {"a": 1, "b": {"c": 2, "d": 4}}"#.to_owned(),
        format!(r#""input": {{"a": 1, "b": {{"c": 2, "d": 3}}}}, "referenceCommit": "{commit}""#),
    ] {
        assert_ne!(digest(&other), task, "{other}");
    }
}

/// Stored samples are compared by this value, so it must stay the same in later versions.
#[test]
fn the_digest_does_not_change_between_versions() {
    let expected = format!(
        "{:x}",
        Sha256::digest(
            r#"{"input":{"task":"x"},"referenceCommit":null,"repository":null,"schema":"zeroshot.benchmark-scenario/v1","startCommit":"8d1f0c7be2a94356f1d20c9b7a4e6835d0c1f2ab"}"#
        )
    );
    assert_eq!(digest(r#""input": {"task": "x"}"#), expected);
}
