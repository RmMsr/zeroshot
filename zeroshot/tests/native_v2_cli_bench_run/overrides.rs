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

const NOTE: &str = "stored as a baseline";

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

#[test]
fn a_profile_replaces_graph_and_plan_but_not_the_scenario() {
    let fixture = Fixture::new();
    save_profile(
        &fixture,
        "other",
        (&saved_graph(&fixture), &plan("saved-model")),
    );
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
    let fixture = Fixture::new();
    save_profile(
        &fixture,
        "saved",
        (&saved_graph(&fixture), &plan("saved-model")),
    );
    set_default_profile(&fixture, "saved");
    fixture.write("exact.json", &plan("exact-model"));
    fixture.write("uniform.json", &uniform("uniform-model"));
    let exact = ("--runtime-config", "exact.json", "exact-model", "high");
    let uniform = (
        "--uniform-runtime-config",
        "uniform.json",
        "uniform-model",
        "low",
    );
    let own = "Exercise the local worker.";
    let saved = "Exercise the saved worker.";
    let without_graph = json!({"graph": null, "runtimePlan": null});
    for (fields, instruction) in [
        (json!({}), own),
        (without_graph, saved),
        (
            json!({"graph": null, "runtimePlan": null, "profile": "saved"}),
            saved,
        ),
        // The plan of the scenario would replace the saved one.
        (json!({"graph": null}), saved),
    ] {
        fixture.scenario("fix", fields.clone());
        for (option, file, model, effort) in [exact, uniform] {
            let stored = fixture.sampled(&[option, file]);
            assert_ran_with(&fixture, &stored, ("worker", model, effort));
            assert_eq!(instructions(&stored), instruction, "{fields} {option}");
        }
    }
}

#[test]
fn a_profile_and_a_runtime_option_are_used_together() {
    let fixture = Fixture::new();
    save_profile(
        &fixture,
        "other",
        (&saved_graph(&fixture), &plan("saved-model")),
    );
    fixture.write("exact.json", &plan("exact-model"));
    fixture.write("uniform.json", &uniform("uniform-model"));
    // Without a runtime option, --profile would be ambiguous for the second scenario.
    for fields in [json!({}), json!({"graph": null})] {
        fixture.scenario("fix", fields);
        for (option, file, model, effort) in [
            ("--runtime-config", "exact.json", "exact-model", "high"),
            (
                "--uniform-runtime-config",
                "uniform.json",
                "uniform-model",
                "low",
            ),
        ] {
            let stored = fixture.sampled(&["--profile", "other", option, file]);
            assert_ran_with(&fixture, &stored, ("worker", model, effort));
            assert_eq!(instructions(&stored), "Exercise the saved worker.");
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

    let stored = fixture.sampled(&["--uniform-runtime-config", "uniform.json"]);

    assert_ran_with(&fixture, &stored, ("worker", "uniform-model", "low"));
}

#[test]
fn a_uniform_config_reaches_the_agents_of_imported_profiles() {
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
    for profile in [&[][..], &["--profile", "importing"]] {
        let options = [&["--uniform-runtime-config", "uniform.json"], profile].concat();
        let stored = fixture.sampled(&options);
        assert_ran_with(&fixture, &stored, ("call.worker", "uniform-model", "low"));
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
            .command(&["bench", "run", "fix", option, file])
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

    let stored = fixture.sampled(&["--warmup", "--uniform-runtime-config", "uniform.json"]);

    assert!(!config.exists());
    assert_eq!(fixture.turns(), 2);
    assert_contains(&fixture.recorded("arguments-1"), &["uniform-model"]);
    assert_ran_with(&fixture, &stored, ("worker", "uniform-model", "low"));
}

#[test]
fn an_overridden_baseline_is_pointed_out() {
    let fixture = Fixture::new();
    fixture.write("exact.json", &plan("exact-model"));
    let option = ["--runtime-config", "exact.json"];

    let stored = fixture.sampled(&option);
    assert_eq!(stored.sample["role"], "baseline");
    assert_eq!(stored.errors.matches(NOTE).count(), 1, "{}", stored.errors);
    let (before, _) = stored.errors.split_once("measured run").assert_value();
    assert_contains(before, &[NOTE, "--experiment NAME"]);

    let stored = fixture.sampled(&[&option[..], &["--experiment", "exact"]].concat());
    assert_eq!(stored.sample["role"], "experiment");
    assert!(!stored.errors.contains(NOTE), "{}", stored.errors);
    assert!(!fixture.sampled(&[]).errors.contains(NOTE));
}

#[test]
fn a_review_grader_keeps_its_own_graph_and_runtime() {
    let fixture = Fixture::new();
    reviewed(&fixture);
    let own = fixture.sampled(&[]).sample["gradings"][0]["conditions"].clone();
    assert_eq!(own["nodes"]["reviewer"]["model"], "gpt-6.1-sol");
    save_profile(
        &fixture,
        "other",
        (&saved_graph(&fixture), &plan("saved-model")),
    );
    fixture.write("exact.json", &plan("exact-model"));
    fixture.write("uniform.json", &uniform("uniform-model"));
    for (options, model) in [
        (["--profile", "other"], "saved-model"),
        (["--runtime-config", "exact.json"], "exact-model"),
        (
            ["--uniform-runtime-config", "uniform.json"],
            "uniform-model",
        ),
    ] {
        let sample = fixture.sampled(&options).sample;
        assert_eq!(sample["conditions"]["nodes"]["worker"]["model"], model);
        assert_eq!(sample["gradings"][0]["conditions"], own, "{options:?}");
    }
}

#[test]
fn a_profile_against_the_plan_of_the_scenario_is_ambiguous() {
    let fixture = Fixture::new();
    save_profile(
        &fixture,
        "other",
        (&fixture.read("graph.json"), &plan("saved-model")),
    );
    let kept = fixture.repository.join("runtime.json");
    let kept = format!("--runtime-config {}", kept.display());
    for fields in [
        json!({"graph": null}),
        json!({"graph": null, "profile": "other"}),
    ] {
        fixture.scenario("fix", fields);
        let problem = fixture.refused(&["fix", "--warmup", "--profile", "other"]);
        let parts = ["`runtimePlan`", &kept, "zeroshot profile show other"];
        assert_contains(&problem, &parts);
    }
}

#[test]
fn unusable_overrides_are_refused_before_anything_starts() {
    let fixture = Fixture::new();
    fixture.write("exact.json", &plan("exact-model"));
    fixture.write("uniform.json", &uniform("uniform-model"));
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
        let problem = fixture.refused(&[&["fix", "--warmup"], options].concat());
        assert_contains(&problem, parts);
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
    let profile = ["fix", "--profile", "delivering"];
    for options in [profile.to_vec(), [&profile[..], &uniform].concat()] {
        let problem = fixture.refused(&options);
        assert_contains(
            &problem,
            &["\"deliver\"", "profile delivering", "--profile"],
        );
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
    let problem = fixture.refused(&["fix", "--runtime-config", "effect.json"]);
    let parts = [
        "\"worker\"",
        "external `effect`",
        "--profile",
        "--runtime-config",
    ];
    assert_contains(&problem, &parts);

    // The uniform configuration is for agents only and leaves the script as it is.
    let stored = fixture.sampled(&uniform);
    assert_eq!(stored.sample["outcome"]["status"], "succeeded");
    assert_eq!(stored.sample["conditions"]["nodes"], json!({}));
    assert_eq!(fixture.turns(), 0);
}
