use openengine_cluster_testkit::TemporaryDirectory;
use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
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
        r#""grader": {"kind": "check", "command": ["npm", "test"]},
           "input": {"a": 1, "b": {"c": 2, "d": 3}}"#,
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

fn problem(error: LoadError) -> String {
    match error {
        LoadError::Invalid(problem) => problem,
        LoadError::Command(error) => error.to_string(),
    }
}

/// Reads the same grader as part of a scenario and from a file of its own.
fn graders(grader: &Value) -> [Result<Grader, String>; 2] {
    let directory = TemporaryDirectory::for_test("bench-grader");
    let root = std::fs::canonicalize(directory.as_path()).assert_value();
    std::fs::write(root.join("text.json"), "not JSON").assert_value();
    let file = root.join("grader.json");
    std::fs::write(&file, grader.to_string()).assert_value();
    let mut document: Value =
        serde_json::from_str(&format!("{{{TASK}, \"input\": null}}")).assert_value();
    document["grader"] = grader.clone();
    let path = root.join("scenario.json");
    std::fs::write(&path, document.to_string()).assert_value();
    let named = read(&path).and_then(|scenario| {
        check_files(&root, &scenario)?;
        Ok(scenario.grader.assert_value())
    });
    [
        named.map_err(problem),
        load_grader(&root, &file).map_err(problem),
    ]
}

#[test]
fn a_check_command_is_read_from_a_scenario_and_from_a_file() {
    let command = json!(["npm", "test", "--", ""]);
    for grader in graders(&json!({"kind": "check", "command": command})) {
        let Grader::Check { command: read } = grader.assert_value() else {
            panic!("another kind of grader");
        };
        assert_eq!(json!(read.as_slice()), command);
    }
}

#[test]
fn a_scenario_without_a_grader_is_stored_without_the_field() {
    let scenario: Scenario =
        serde_json::from_str(&format!("{{{TASK}, \"input\": null}}")).assert_value();
    assert_eq!(scenario.grader, None);
    let stored = serde_json::to_value(&scenario).assert_value();
    assert_eq!(stored.get("grader"), None);
}

#[test]
fn a_malformed_grader_is_rejected_with_a_hint() {
    let long = vec!["x"; 129];
    for (grader, parts) in [
        (json!({"kind": "vote"}), &["kind", "\"check\""][..]),
        (json!({"command": ["npm"]}), &["kind", "\"check\""]),
        (json!({"kind": "check"}), &["command", "\"EXECUTABLE\""]),
        (
            json!({"kind": "check", "command": "npm test"}),
            &["command", "\"EXECUTABLE\""],
        ),
        (json!({"kind": "check", "command": []}), &["128 entries"]),
        (json!({"kind": "check", "command": [" "]}), &["128 entries"]),
        (
            json!({"kind": "check", "command": ["a\u{0}b"]}),
            &["128 entries"],
        ),
        (json!({"kind": "check", "command": long}), &["128 entries"]),
        (
            json!({"kind": "check", "command": ["npm"], "timeout": 5}),
            &["unknown field", "timeout", "remove the field"],
        ),
        (
            json!({"kind": "review", "graph": "text.json"}),
            &["runtimePlan", "\"review\""],
        ),
        (
            json!({"kind": "review", "graph": "../g.json", "runtimePlan": "text.json"}),
            &["graph` must be a path inside the checkout", "checkout root"],
        ),
        (
            json!({"kind": "review", "graph": "missing.json", "runtimePlan": "text.json"}),
            &["missing.json", "correct the file"],
        ),
        (
            json!({"kind": "review", "graph": "text.json", "runtimePlan": "text.json"}),
            &["grader graph", "text.json", "correct the file"],
        ),
    ] {
        for read in graders(&grader) {
            let problem = read.assert_error();
            for part in parts {
                assert!(problem.contains(part), "{grader}: no {part:?} in {problem}");
            }
        }
    }
}
