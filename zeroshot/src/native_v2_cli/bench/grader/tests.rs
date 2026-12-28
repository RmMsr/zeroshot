use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
use serde_json::json;

use super::perform::counted;
use super::*;
use crate::native_v2_candidate::test_support::full_graph;
use crate::native_v2_cli::bench::grading::GradingResult;

fn example() -> GraphSpec {
    serde_json::from_str(include_str!(
        "../../../../../docs/assets/benchmark-review/review.graph.json"
    ))
    .assert_value()
}

fn finding(severity: Value) -> Value {
    json!({"kind": "record", "fields": {
        "severity": severity,
        "title": {"required": true, "type": {"kind": "string"}},
    }})
}

fn severity(labels: &[&str], required: bool) -> Value {
    json!({"required": required, "type": {"kind": "enum", "values": labels}})
}

fn output(items: &Value, required: bool) -> Value {
    json!({"kind": "record", "fields": {
        "findings": {"required": required, "type": {"kind": "array", "items": items}},
        "summary": {"required": false, "type": {"kind": "string"}},
    }})
}

fn succeed(name: &str, output: &Value) -> Value {
    json!({"kind": "succeed", "name": name, "output": output, "bindings": []})
}

#[test]
fn the_documented_example_fulfils_the_contract() {
    let graph = example();
    check_output(&graph).assert_value();
    let task = json!({"task": "Add JSON output to the status command"});
    let commit = SourceRevisionId::new("8d1f0c7be2a94356f1d20c9b7a4e6835d0c1f2ab").assert_value();
    let input = review_input(&task, &commit, &commit);
    crate::native_v2_files::inputs::validate_input(&graph.initial_input, &input).assert_value();
}

#[test]
fn an_output_with_countable_findings_is_accepted() {
    for labels in [&["high", "medium", "low"][..], &["high"]] {
        let output = output(&finding(severity(labels, true)), true);
        check_output(&full_graph(vec![succeed("done", &output)])).assert_value();
    }
}

#[test]
fn an_output_without_countable_findings_is_refused() {
    let countable = output(&finding(severity(&["high", "medium", "low"], true)), true);
    for other in [
        json!({"kind": "null"}),
        json!({"kind": "record", "fields": {}}),
        output(&finding(severity(&["high"], true)), false),
        output(&finding(severity(&["high"], false)), true),
        output(&finding(severity(&["high", "critical"], true)), true),
        output(
            &finding(json!({"required": true, "type": {"kind": "string"}})),
            true,
        ),
        output(&json!({"kind": "string"}), true),
    ] {
        // One good way to succeed does not make up for a bad one.
        let graph = full_graph(vec![succeed("good", &countable), succeed("bad", &other)]);
        let error = check_output(&graph).assert_error().to_string();
        assert!(
            error.contains("\"bad\"") && error.contains("`severity`"),
            "{other}: {error}"
        );
    }
}

#[test]
fn a_graph_that_cannot_succeed_is_refused() {
    let fail = json!({"kind": "fail", "name": "never", "reason": "never"});
    let graph = full_graph(vec![fail]);
    let error = check_output(&graph).assert_error().to_string();
    assert!(error.contains("no `succeed` node"), "{error}");
}

#[test]
fn findings_are_counted_per_severity() {
    let found = |severities: &[&str]| {
        let findings: Vec<_> = severities
            .iter()
            .map(|severity| json!({"severity": severity}))
            .collect();
        counted(&json!({"findings": findings, "summary": "text"}))
    };
    assert_eq!(
        found(&["low", "high", "low", "medium", "low"]),
        GradingResult::Reviewed {
            high: 1,
            medium: 1,
            low: 3
        }
    );
    assert_eq!(
        found(&[]),
        GradingResult::Reviewed {
            high: 0,
            medium: 0,
            low: 0
        }
    );
    for unexpected in [found(&["critical"]), counted(&Value::Null)] {
        assert_eq!(unexpected.problem(), Some("unexpected_output"));
    }
}

#[test]
fn a_missing_program_is_found_before_a_run_unless_the_run_may_create_it() {
    let root = std::env::temp_dir();
    let prepare = |program: &str| {
        let command = ScriptCommand::new(vec![program.to_owned()]).assert_value();
        PreparedCheck::prepare(command, &root).map(drop)
    };
    let error = prepare("zeroshot-no-such-program")
        .assert_error()
        .to_string();
    assert!(
        error.contains("zeroshot-no-such-program") && error.contains("`command`"),
        "{error}"
    );
    prepare("./created-by-the-run").assert_value();
}
