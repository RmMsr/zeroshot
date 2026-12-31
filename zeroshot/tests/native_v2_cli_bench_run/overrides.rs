//! `bench run` with `--profile`, `--runtime-config` and `--uniform-runtime-config`.
use std::fs;
use std::path::PathBuf;

use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::{Value, json};

use super::fixture::{Fixture, Stored, runtime};
use super::grading::reviewed;
use super::refusals::{
    assert_contains, delivering_graph, save_profile, script_graph, set_default_profile,
};

/// Every sample of an overridden run belongs to an experiment.
const EXPERIMENT: [&str; 2] = ["--experiment", "override"];

/// The runtime options with the files of `save_overrides`, and the model and effort in them.
const EXACT: (&str, &str, &str, &str) = ("--runtime-config", "exact.json", "exact-model", "high");
const UNIFORM: (&str, &str, &str, &str) = (
    "--uniform-runtime-config",
    "uniform.json",
    "uniform-model",
    "low",
);

/// The fixture's exact plan with another model.
fn plan(model: &str) -> Value {
    let mut plan = runtime();
    plan["nodes"]["worker"]["model"] = json!(model);
    plan
}

/// One agent configuration without nodes. Its effort differs from the fixture's plan.
fn uniform(model: &str) -> Value {
    let mut config = runtime();
    let fields = config.as_object_mut().assert_value();
    fields.remove("nodes");
    fields.insert("model".to_owned(), json!(model));
    fields.insert("effort".to_owned(), json!("low"));
    fields.insert(
        "connections".to_owned(),
        json!({"openai": ["OPENAI_API_KEY"]}),
    );
    config
}

/// The fixture's graph with instructions that tell it from the scenario's own.
fn saved_graph(fixture: &Fixture) -> Value {
    let mut graph = fixture.read("graph.json");
    graph["root"]["children"][0]["instructions"] = json!("Exercise the saved worker.");
    graph
}

/// The plan saved with the profile `other`. Its session scope differs from the fixture's plan.
fn saved_plan() -> Value {
    let mut plan = plan("saved-model");
    plan["nodes"]["worker"]["sessionScope"] = json!("node_instance");
    plan
}

fn with_overrides() -> Fixture {
    let fixture = Fixture::new();
    save_overrides(&fixture);
    fixture
}

/// The saved profile `other` and the files `exact.json` and `uniform.json`.
fn save_overrides(fixture: &Fixture) {
    save_profile(fixture, "other", (&saved_graph(fixture), &saved_plan()));
    fixture.write("exact.json", &plan("exact-model"));
    fixture.write("uniform.json", &uniform("uniform-model"));
}

fn overridden(fixture: &Fixture, options: &[&str]) -> Stored {
    fixture.sampled(&[options, &EXPERIMENT].concat())
}

fn refused(fixture: &Fixture, options: &[&str]) -> String {
    fixture.refused(&[&["fix", "--warmup"], options, &EXPERIMENT].concat())
}

/// The last run used this configuration for the agent node `node`, and its sample says so.
fn assert_ran_with(fixture: &Fixture, stored: &Stored, (node, model, effort): (&str, &str, &str)) {
    let Stored { sample, errors, .. } = stored;
    assert_eq!(sample["outcome"]["status"], "succeeded", "{errors}");
    let arguments = fixture.recorded(&format!("arguments-{}", fixture.turns()));
    assert_contains(&arguments, &[model, effort]);
    let conditions = &sample["conditions"];
    let binding = &conditions["runtimePlan"]["plan"]["nodes"][node];
    for recorded in [&conditions["nodes"][node], binding] {
        assert_eq!(recorded["model"], model, "{conditions}");
        assert_eq!(recorded["effort"], effort, "{conditions}");
    }
}

fn instructions(stored: &Stored) -> &Value {
    &stored.sample["conditions"]["graph"]["spec"]["root"]["children"][0]["instructions"]
}

fn recorded_plan(stored: &Stored) -> &Value {
    &stored.sample["conditions"]["runtimePlan"]["plan"]
}

/// A plan leaves out the default scope.
fn session_scope(stored: &Stored) -> &str {
    let scope = &recorded_plan(stored)["nodes"]["worker"]["sessionScope"];
    scope.as_str().unwrap_or("execution")
}

#[test]
fn a_profile_replaces_graph_and_plan_but_not_the_scenario() {
    let fixture = with_overrides();
    let file = fixture.repository.join(".zeroshot/benchmarks/fix.json");
    let scenario = fs::read(&file).assert_value();
    let baseline = fixture.sampled(&[]);
    assert_ran_with(&fixture, &baseline, ("worker", "gpt-5.6", "high"));

    for name in ["other", "local:other"] {
        let stored = fixture.sampled(&["--profile", name, "--experiment", "other profile"]);
        assert_ran_with(&fixture, &stored, ("worker", "saved-model", "high"));
        assert_eq!(instructions(&stored), "Exercise the saved worker.");
        assert_eq!(stored.sample["scenario"], baseline.sample["scenario"]);
        assert_ne!(stored.sample["fingerprint"], baseline.sample["fingerprint"]);
        assert_eq!(stored.sample["role"], "experiment");
    }
    assert_eq!(fs::read(&file).assert_value(), scenario);
}

#[test]
fn a_runtime_option_keeps_the_graph_that_the_scenario_selects() {
    let fixture = with_overrides();
    set_default_profile(&fixture, "other");
    let own = ("Exercise the local worker.", "execution");
    let saved = "Exercise the saved worker.";
    let without_graph = json!({"graph": null, "runtimePlan": null});
    let own_profile = json!({"graph": null, "runtimePlan": null, "profile": "other"});
    for (fields, (instruction, scope)) in [
        (json!({}), own),
        (without_graph, (saved, "node_instance")),
        (own_profile, (saved, "node_instance")),
        // The plan of the scenario replaces the saved one, also below a uniform configuration.
        (json!({"graph": null}), (saved, "execution")),
    ] {
        fixture.scenario("fix", fields.clone());
        for ((option, file, model, effort), scope) in [(EXACT, "execution"), (UNIFORM, scope)] {
            let stored = overridden(&fixture, &[option, file]);
            assert_ran_with(&fixture, &stored, ("worker", model, effort));
            assert_eq!(instructions(&stored), instruction, "{fields} {option}");
            assert_eq!(session_scope(&stored), scope, "{fields} {option}");
        }
    }
}

#[test]
fn a_profile_and_a_runtime_option_are_used_together() {
    let fixture = with_overrides();
    // Only an exact plan says what replaces the plan of the second scenario.
    for (fields, runtime_options) in [
        (
            json!({}),
            &[(EXACT, "execution"), (UNIFORM, "node_instance")][..],
        ),
        (json!({"graph": null}), &[(EXACT, "execution")]),
    ] {
        fixture.scenario("fix", fields);
        for ((option, file, model, effort), scope) in runtime_options {
            let stored = overridden(&fixture, &["--profile", "other", option, file]);
            assert_ran_with(&fixture, &stored, ("worker", model, effort));
            assert_eq!(instructions(&stored), "Exercise the saved worker.");
            assert_eq!(session_scope(&stored), *scope, "{option}");
        }
    }
}

#[test]
fn a_uniform_config_replaces_settings_that_could_not_run() {
    let fixture = Fixture::new();
    let mut unusable = plan("gpt-5.6");
    unusable["nodes"]["worker"]["lane"] = json!({"harness": "absent", "provider": "openai"});
    fixture.write("runtime.json", &unusable);
    fixture.write("uniform.json", &uniform("uniform-model"));
    assert_contains(&fixture.refused(&["fix"]), &["absent"]);

    let stored = overridden(&fixture, &["--uniform-runtime-config", "uniform.json"]);

    assert_ran_with(&fixture, &stored, ("worker", "uniform-model", "low"));
}

#[test]
fn only_a_uniform_config_reaches_the_agents_of_imported_profiles() {
    let fixture = Fixture::new();
    save_profile(
        &fixture,
        "leaf",
        (&fixture.read("graph.json"), &plan("saved-model")),
    );
    let mut importing = fixture.read("graph.json");
    importing["root"]["children"] = json!([
        {"kind": "profile", "name": "call", "profile": "leaf"},
        {"kind": "succeed", "name": "done", "output": {"kind": "null"}, "bindings": []},
    ]);
    let mut own_nodes = runtime();
    own_nodes["nodes"] = json!({});
    save_profile(&fixture, "importing", (&importing, &own_nodes));
    fixture.write("graph.json", &importing);
    fixture.write("runtime.json", &own_nodes);
    fixture.write("uniform.json", &uniform("uniform-model"));
    let mut exact = own_nodes;
    exact["maxConcurrency"] = json!(3);
    fixture.write("exact.json", &exact);
    for profile in [&[][..], &["--profile", "importing"]] {
        let options = [&["--uniform-runtime-config", "uniform.json"], profile].concat();
        let stored = overridden(&fixture, &options);
        assert_ran_with(&fixture, &stored, ("call.worker", "uniform-model", "low"));

        // An exact plan names the nodes of the authored graph, so the import keeps its own.
        let options = [&["--runtime-config", "exact.json"], profile].concat();
        let stored = overridden(&fixture, &options);
        assert_ran_with(&fixture, &stored, ("call.worker", "saved-model", "high"));
        assert_eq!(recorded_plan(&stored)["maxConcurrency"], 3);
    }
}

#[test]
fn option_paths_are_relative_to_the_current_folder_and_may_leave_the_checkout() {
    let fixture = Fixture::new();
    let folder = fixture.repository.join("nested");
    fs::create_dir(&folder).assert_value();
    fixture.write("plan.json", &plan("root-model"));
    fixture.write("nested/plan.json", &plan("nested-model"));
    let outside = fixture.path("uniform.json");
    fs::write(&outside, uniform("outside-model").to_string()).assert_value();
    let outside = outside.to_str().assert_value();
    for (option, file, model) in [
        ("--runtime-config", "plan.json", "nested-model"),
        (
            "--uniform-runtime-config",
            "../../uniform.json",
            "outside-model",
        ),
        ("--uniform-runtime-config", outside, "outside-model"),
    ] {
        let output = fixture
            .command(&[&["bench", "run", "fix", option, file][..], &EXPERIMENT].concat())
            .current_dir(&folder)
            .output()
            .assert_value();
        let stored = Stored::printed(&output);
        assert_eq!(
            stored.sample["conditions"]["nodes"]["worker"]["model"],
            model
        );
    }
}

#[test]
fn the_warm_up_uses_the_overrides_too() {
    let fixture = Fixture::new();
    fixture.write("uniform.json", &uniform("uniform-model"));
    // The files are read once, so a change during the warm-up has no effect.
    let config: PathBuf = fixture.repository.join("uniform.json");
    fixture.agent(&format!(
        "rm -f '{}'; echo done > added.txt",
        config.display()
    ));

    let options = ["--warmup", "--uniform-runtime-config", "uniform.json"];
    let stored = overridden(&fixture, &options);

    assert!(!config.exists());
    assert_eq!(fixture.turns(), 2);
    assert_contains(&fixture.recorded("arguments-1"), &["uniform-model"]);
    assert_ran_with(&fixture, &stored, ("worker", "uniform-model", "low"));
}

#[test]
fn overrides_need_an_experiment() {
    let fixture = with_overrides();
    let options = [
        ["--profile", "other"],
        [EXACT.0, EXACT.1],
        [UNIFORM.0, UNIFORM.1],
    ];
    for option in options {
        for warm_up in [&[][..], &["--warmup"]] {
            let problem = fixture.refused(&[&["fix"], &option[..], warm_up].concat());
            let parts = [
                "--experiment NAME",
                "later comparisons",
                "the scenario or your default profile",
            ];
            assert_contains(&problem, &parts);
        }
    }

    for option in options {
        let sample = overridden(&fixture, &option).sample;
        assert_eq!(sample["role"], "experiment", "{option:?}");
        assert_eq!(sample["experiment"], EXPERIMENT[1]);
    }
    assert_eq!(fixture.sampled(&[]).sample["role"], "baseline");
}

#[test]
fn a_review_grader_keeps_its_own_graph_and_runtime() {
    let fixture = Fixture::new();
    reviewed(&fixture);
    let own = fixture.sampled(&[]).sample["gradings"][0]["conditions"].clone();
    assert_eq!(own["nodes"]["reviewer"]["model"], "gpt-6.1-sol");
    save_overrides(&fixture);
    for (options, model) in [
        (["--profile", "other"], "saved-model"),
        ([EXACT.0, EXACT.1], EXACT.2),
        ([UNIFORM.0, UNIFORM.1], UNIFORM.2),
    ] {
        let sample = overridden(&fixture, &options).sample;
        assert_eq!(sample["conditions"]["nodes"]["worker"]["model"], model);
        assert_eq!(sample["gradings"][0]["conditions"], own, "{options:?}");
    }
}

#[test]
fn a_profile_against_the_plan_of_the_scenario_is_ambiguous() {
    let fixture = with_overrides();
    let kept = fixture.repository.join("runtime.json");
    let kept = format!("'{}'", kept.display());
    let keep = format!("--runtime-config {kept}");
    let profile = ["--profile", "other"];
    for fields in [
        json!({"graph": null}),
        json!({"graph": null, "profile": "other"}),
    ] {
        fixture.scenario("fix", fields);
        let shared = ["ambiguous", "`runtimePlan`", "zeroshot profile show other"];
        let problem = refused(&fixture, &profile);
        assert_contains(&problem, &[&shared[..], &[&keep]].concat());

        // The file changes only the agents of a plan, so it does not say which plan is meant.
        let problem = refused(&fixture, &[profile, [UNIFORM.0, UNIFORM.1]].concat());
        let replace = "replace --uniform-runtime-config with --runtime-config";
        assert_contains(&problem, &[&shared[..], &[&kept, replace]].concat());
    }
}

#[test]
fn unusable_overrides_are_refused_before_anything_starts() {
    let fixture = with_overrides();
    fs::write(fixture.repository.join("broken.json"), "{").assert_value();
    for (options, parts) in [
        (&["--profile", "absent"][..], &["absent", "not found"][..]),
        (
            &["--profile", "user:other"],
            &["other", "--profile", "local"],
        ),
        (
            &["--profile", "org:other"],
            &["other", "--profile", "local"],
        ),
        (&["--profile", "team:other"], &["--profile", "scope"]),
        (
            &["--runtime-config", "absent.json"],
            &["runtime config", "absent.json"],
        ),
        (
            &["--runtime-config", "broken.json"],
            &["runtime config", "broken.json"],
        ),
        (
            &["--runtime-config", "uniform.json"],
            &["runtime config", "uniform.json"],
        ),
        (
            &["--uniform-runtime-config", "absent.json"],
            &["uniform runtime config", "absent.json"],
        ),
        (
            &["--uniform-runtime-config", "exact.json"],
            &["uniform runtime config", "exact.json"],
        ),
        (
            &[
                "--runtime-config",
                "exact.json",
                "--uniform-runtime-config",
                "uniform.json",
            ],
            &[
                "--runtime-config",
                "--uniform-runtime-config",
                "cannot be used with",
            ],
        ),
    ] {
        assert_contains(&refused(&fixture, options), parts);
    }
}

#[test]
fn overrides_that_would_act_outside_the_run_are_refused() {
    let fixture = Fixture::new();
    let mut delivery = runtime();
    delivery["nodes"] = json!({"deliver": {"kind": "git_delivery"}});
    save_profile(
        &fixture,
        "delivering",
        (&delivering_graph(&fixture), &delivery),
    );
    fixture.write("uniform.json", &uniform("uniform-model"));
    let uniform = ["--uniform-runtime-config", "uniform.json"];
    let profile = ["--profile", "delivering"];
    let remedy = "--profile and --experiment";
    for options in [profile.to_vec(), [profile, uniform].concat()] {
        let problem = refused(&fixture, &options);
        assert_contains(&problem, &["\"deliver\"", "profile delivering", remedy]);
    }

    let script = json!({"kind": "script", "command": ["sh", "-c", "cat > added.txt; echo null"]});
    let mut effect = script.clone();
    effect["effect"] = json!({"namespace": "billing.create-invoice", "keyField": "invoiceId"});
    for (file, binding) in [("runtime.json", script), ("effect.json", effect)] {
        let mut plan = runtime();
        plan["nodes"]["worker"] = binding;
        fixture.write(file, &plan);
    }
    fixture.write("graph.json", &script_graph(&fixture));
    fixture.scenario("fix", json!({"input": {"invoiceId": "invoice-42"}}));
    let problem = refused(&fixture, &["--runtime-config", "effect.json"]);
    let remedy = "--profile or --runtime-config, together with --experiment";
    assert_contains(&problem, &["\"worker\"", "external `effect`", remedy]);

    // The uniform configuration is for agents only and leaves the script as it is.
    let stored = overridden(&fixture, &uniform);
    assert_eq!(stored.sample["outcome"]["status"], "succeeded");
    assert_eq!(stored.sample["conditions"]["nodes"], json!({}));
    assert_eq!(fixture.turns(), 0);
}
