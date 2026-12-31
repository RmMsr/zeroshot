//! Every valid shape of a scenario with every allowed combination of options.
use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};

use super::*;
use crate::native_v2_cli::parser::parse_profile_reference;

const SCENARIO_PLAN: &str = "/checkout/plan.json";

fn reference(name: &str) -> ProfileReference {
    parse_profile_reference(name.to_owned()).assert_value()
}

fn graph(plan: &str) -> WorkflowSource {
    WorkflowSource::Graph {
        graph: PathBuf::from("/checkout/graph.json"),
        runtime_plan: PathBuf::from(plan),
    }
}

fn profile(name: Option<&str>, plan: Option<&str>) -> WorkflowSource {
    WorkflowSource::Profile {
        reference: name.map(reference),
        runtime_plan: plan.map(PathBuf::from),
    }
}

fn overrides(profile: Option<&str>, runtime: Option<RuntimeOverride>) -> Overrides {
    Overrides {
        profile: profile.map(reference),
        runtime,
    }
}

/// The scenario's own workflow, then the same with the plan `exact.json`, and whether a named
/// profile is ambiguous.
fn shapes() -> [(WorkflowSource, WorkflowSource, bool); 5] {
    let exact = Some("exact.json");
    let plan = Some(SCENARIO_PLAN);
    [
        (profile(None, None), profile(None, exact), false),
        (
            profile(Some("own"), None),
            profile(Some("own"), exact),
            false,
        ),
        (profile(None, plan), profile(None, exact), true),
        (
            profile(Some("own"), plan),
            profile(Some("own"), exact),
            true,
        ),
        (graph(SCENARIO_PLAN), graph("exact.json"), false),
    ]
}

fn exact() -> Option<RuntimeOverride> {
    Some(RuntimeOverride::Exact("exact.json".into()))
}

fn uniform() -> Option<RuntimeOverride> {
    Some(RuntimeOverride::Uniform("uniform.json".into()))
}

fn assert_selected(
    scenario: &WorkflowSource,
    options: Overrides,
    expected: (&WorkflowSource, bool),
) {
    let context = format!("{scenario:?} with {options:?}");
    let workflow = options
        .applied_to(scenario.clone())
        .assert_value_with(&context);
    let expected = BenchmarkWorkflow {
        source: expected.0.clone(),
        uniform_runtime: expected.1.then(|| PathBuf::from("uniform.json")),
    };
    assert_eq!(workflow, expected, "{context}");
}

#[test]
fn without_a_named_profile_the_scenario_keeps_its_graph_or_profile() {
    for (scenario, with_exact_plan, _) in shapes() {
        assert_selected(&scenario, overrides(None, None), (&scenario, false));
        assert_selected(
            &scenario,
            overrides(None, exact()),
            (&with_exact_plan, false),
        );
        // The plan of the scenario stays the base of the uniform configuration.
        assert_selected(&scenario, overrides(None, uniform()), (&scenario, true));
    }
}

#[test]
fn a_named_profile_with_a_runtime_option_uses_nothing_of_the_scenario() {
    let saved = profile(Some("local:other"), None);
    let replaced = profile(Some("local:other"), Some("exact.json"));
    for (scenario, ..) in shapes() {
        let name = Some("local:other");
        assert_selected(&scenario, overrides(name, exact()), (&replaced, false));
        assert_selected(&scenario, overrides(name, uniform()), (&saved, true));
    }
}

#[test]
fn a_named_profile_alone_is_ambiguous_if_the_scenario_has_a_plan_without_a_graph() {
    let mut rejected = 0;
    for (scenario, _, is_ambiguous) in shapes() {
        let options = overrides(Some("other"), None);
        if !is_ambiguous {
            assert_selected(&scenario, options, (&profile(Some("other"), None), false));
            continue;
        }
        let error = options.applied_to(scenario).assert_error();
        assert!(matches!(error, NativeV2CliError::Usage(_)), "{error:?}");
        let error = error.to_string();
        for part in [
            "ambiguous",
            "`runtimePlan`",
            "--runtime-config /checkout/plan.json",
            "zeroshot profile show other",
        ] {
            assert!(error.contains(part), "missing {part:?} in: {error}");
        }
        rejected += 1;
    }
    assert_eq!(rejected, 2);
}

/// Resolving the ambiguity would not help, so it is not what the message is about.
#[test]
fn a_target_profile_is_refused_for_every_scenario() {
    for (scenario, ..) in shapes() {
        for name in ["user:other", "org:other"] {
            let options = overrides(Some(name), None);
            let error = options.applied_to(scenario.clone()).assert_error();
            let error = error.to_string();
            assert!(error.contains("target profile other"), "{error}");
            assert!(error.contains("--profile"), "{error}");
        }
    }
}

#[test]
fn any_option_is_an_override() {
    assert!(!overrides(None, None).are_given());
    assert!(overrides(Some("other"), None).are_given());
    assert!(overrides(None, exact()).are_given());
    assert!(overrides(None, uniform()).are_given());
}
