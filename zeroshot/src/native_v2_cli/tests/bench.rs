use super::*;

fn bench_add_scenario(values: &[&str]) -> Result<NativeV2CliCommand, NativeV2CliError> {
    let mut arguments = vec!["bench", "add-scenario"];
    arguments.extend(values);
    parse_native_v2_args(args(&arguments))
}

#[test]
fn bench_add_scenario_takes_a_commit_and_optional_name_and_input() {
    assert_eq!(
        bench_add_scenario(&["--from-commit", "abc123"]).assert_value(),
        NativeV2CliCommand::Bench(BenchCommand::AddScenario {
            from_commit: "abc123".to_owned(),
            name: None,
            input: None,
        })
    );
    assert_eq!(
        bench_add_scenario(&[
            "--from-commit",
            "abc123",
            "--name",
            "Fix_1-a",
            "--input",
            "in.json"
        ])
        .assert_value(),
        NativeV2CliCommand::Bench(BenchCommand::AddScenario {
            from_commit: "abc123".to_owned(),
            name: Some("Fix_1-a".to_owned()),
            input: Some(PathBuf::from("in.json")),
        })
    );
}

#[test]
fn bench_add_scenario_requires_a_commit() {
    let error = bench_add_scenario(&["--name", "fix"])
        .assert_error()
        .to_string();
    assert!(error.contains("--from-commit <SHA>"), "{error}");
}

#[test]
fn bench_add_scenario_limits_names_to_safe_file_and_branch_components() {
    let longest = "a".repeat(64);
    assert!(bench_add_scenario(&["--from-commit", "abc123", "--name", &longest]).is_ok());

    let too_long = "a".repeat(65);
    for name in ["", "a.b", "a/b", "..", "a b", "_a", "-a", "ä", &too_long] {
        let option = format!("--name={name}");
        let error = bench_add_scenario(&["--from-commit", "abc123", &option])
            .assert_error()
            .to_string();
        assert!(error.contains("--name"), "{name:?}: {error}");
    }
}

#[test]
fn bench_add_is_no_subcommand() {
    let error = parse_native_v2_args(args(&["bench", "add", "--from-commit", "abc123"]))
        .assert_error()
        .to_string();
    assert!(error.contains("unrecognized subcommand 'add'"), "{error}");
}

#[test]
fn bench_list_takes_no_options() {
    assert_eq!(
        parse_native_v2_args(args(&["bench", "list"])).assert_value(),
        NativeV2CliCommand::Bench(BenchCommand::List)
    );
    assert!(parse_native_v2_args(args(&["bench", "list", "--json"])).is_err());
}

fn bench_run(values: &[&str]) -> Result<BenchRunArgs, String> {
    let mut arguments = vec!["bench", "run"];
    arguments.extend(values);
    match parse_native_v2_args(args(&arguments)) {
        Ok(NativeV2CliCommand::Bench(BenchCommand::Run(run))) => Ok(run),
        Ok(command) => panic!("{command:?}"),
        Err(error) => Err(error.to_string()),
    }
}

#[test]
fn bench_run_takes_a_scenario_and_optional_labels() {
    assert_eq!(
        bench_run(&["fix"]).assert_value(),
        BenchRunArgs {
            scenario: "fix".to_owned(),
            experiment: None,
            tags: Vec::new(),
            profile: None,
            runtime_config: None,
            uniform_runtime_config: None,
            warmup: false,
            push: false,
            allow_pr: false,
            source_provider: None,
            source_base_url: None,
        }
    );
    let arguments = [
        "fix",
        "--experiment",
        "terser prompt",
        "--tag",
        "model=a=b",
        "--tag",
        "empty=",
        "--warmup",
    ];
    assert_eq!(
        bench_run(&arguments).assert_value(),
        BenchRunArgs {
            scenario: "fix".to_owned(),
            experiment: Some("terser prompt".to_owned()),
            tags: vec![
                ("model".to_owned(), "a=b".to_owned()),
                ("empty".to_owned(), String::new()),
            ],
            profile: None,
            runtime_config: None,
            uniform_runtime_config: None,
            warmup: true,
            push: false,
            allow_pr: false,
            source_provider: None,
            source_base_url: None,
        }
    );
}

#[test]
fn bench_run_takes_a_profile_and_one_runtime_option() {
    let profile = ["--profile", "other"];
    let exact = ["--runtime-config", "plan.json"];
    let uniform = ["--uniform-runtime-config", "../uniform.json"];
    for (options, expected) in [
        (profile.to_vec(), (Some("other"), None, None)),
        (exact.to_vec(), (None, Some("plan.json"), None)),
        (uniform.to_vec(), (None, None, Some("../uniform.json"))),
        (
            [profile, exact].concat(),
            (Some("other"), Some("plan.json"), None),
        ),
        (
            [profile, uniform].concat(),
            (Some("other"), None, Some("../uniform.json")),
        ),
    ] {
        let run = bench_run(&[&["fix"], &options[..]].concat()).assert_value();
        let (name, exact, uniform) = expected;
        let selected = run.profile.map(|reference| reference.name.to_string());
        assert_eq!(selected.as_deref(), name, "{options:?}");
        assert_eq!(run.runtime_config, exact.map(PathBuf::from));
        assert_eq!(run.uniform_runtime_config, uniform.map(PathBuf::from));
    }

    let local = bench_run(&["fix", "--profile", "local:other"]).assert_value();
    let qualifier = local.profile.assert_value().qualifier;
    assert_eq!(
        qualifier,
        Some(crate::native_v2_cli::ProfileQualifier::Local)
    );

    for options in [
        [exact, uniform].concat(),
        [uniform, exact].concat(),
        [profile, exact, uniform].concat(),
    ] {
        let error = bench_run(&[&["fix"], &options[..]].concat()).assert_error();
        for part in [exact[0], uniform[0], "cannot be used with"] {
            assert!(error.contains(part), "{options:?}: {error}");
        }
    }
}

#[test]
fn bench_run_delivers_only_on_request() {
    for (options, push, allow_pr) in [
        (&["--push"][..], true, false),
        (&["--allow-pr"], false, true),
        (&["--push", "--allow-pr"], true, true),
    ] {
        let arguments = [&["fix"], options].concat();
        let run = bench_run(&arguments).assert_value();
        assert_eq!((run.push, run.allow_pr), (push, allow_pr), "{options:?}");
    }
}

#[test]
fn bench_run_selects_a_forge_only_as_a_pair_and_for_a_pull_request() {
    let provider = ["--source-provider", "source.forgejo"];
    let base_url = ["--source-base-url", "https://forge.example/install"];
    let selection = [&provider[..], &base_url].concat();
    let run = bench_run(&[&["fix", "--allow-pr"], &selection[..]].concat()).assert_value();
    let selected = (run.source_provider, run.source_base_url);
    assert_eq!(
        (
            selected.0.assert_value().as_str(),
            selected.1.assert_value().as_str()
        ),
        (provider[1], base_url[1])
    );

    for (options, problem) in [
        (
            [&["--allow-pr"], &provider[..]].concat(),
            "--source-base-url",
        ),
        (
            [&["--allow-pr"], &base_url[..]].concat(),
            "--source-provider",
        ),
        (selection.clone(), "--allow-pr"),
        ([&["--push"], &selection[..]].concat(), "--allow-pr"),
        (
            vec![
                "--allow-pr",
                "--source-provider=x",
                "--source-base-url=http://forge.example",
            ],
            "--source-base-url",
        ),
    ] {
        let error = bench_run(&[&["fix"], &options[..]].concat()).assert_error();
        assert!(error.contains(problem), "{options:?}: {error}");
    }
}

#[test]
fn bench_run_rejects_malformed_names_and_labels() {
    for (arguments, option) in [
        (&[][..], "<SCENARIO>"),
        (&["a/b"], "<SCENARIO>"),
        (&["fix", "--experiment="], "--experiment"),
        (&["fix", "--experiment", "two\nlines"], "--experiment"),
        (&["fix", "--tag", "key"], "--tag"),
        (&["fix", "--tag", "=value"], "--tag"),
        (&["fix", "--profile="], "--profile"),
        (&["fix", "--profile", "team:other"], "--profile"),
        (&["fix", "--profile", "local:"], "--profile"),
    ] {
        let error = bench_run(arguments).assert_error();
        assert!(error.contains(option), "{arguments:?}: {error}");
    }
}

fn bench_grade(values: &[&str]) -> Result<BenchGradeArgs, String> {
    let mut arguments = vec!["bench", "grade"];
    arguments.extend(values);
    match parse_native_v2_args(args(&arguments)) {
        Ok(NativeV2CliCommand::Bench(BenchCommand::Grade(grade))) => Ok(grade),
        Ok(command) => panic!("{command:?}"),
        Err(error) => Err(error.to_string()),
    }
}

const SAMPLE: &str = "01a2af6c-1dae-7c02-8e10-d83cbcd72ebc";
const OTHER: &str = "01a2af6c-1956-7d03-9e83-2ed49698a8c6";

#[test]
fn bench_grade_takes_a_sample_and_at_most_one_other_grader() {
    let expected = |grader: Option<&str>, like: Option<&str>| BenchGradeArgs {
        sample: SAMPLE.to_owned(),
        grader: grader.map(PathBuf::from),
        like: like.map(str::to_owned),
    };
    for (options, arguments) in [
        (&[][..], expected(None, None)),
        (
            &["--grader", "grader.json"],
            expected(Some("grader.json"), None),
        ),
        (&["--like", OTHER], expected(None, Some(OTHER))),
    ] {
        assert_eq!(
            bench_grade(&[&[SAMPLE], options].concat()).assert_value(),
            arguments
        );
    }
}

#[test]
fn bench_grade_rejects_anything_but_sample_ids() {
    for (arguments, option) in [
        (&[][..], "<SAMPLE>"),
        (&["fix"], "<SAMPLE>"),
        (&["../../fix"], "<SAMPLE>"),
        (&[SAMPLE, "--like", "fix"], "--like"),
        (
            &[SAMPLE, "--like", OTHER, "--grader", "grader.json"],
            "--grader",
        ),
    ] {
        let error = bench_grade(arguments).assert_error();
        assert!(error.contains(option), "{arguments:?}: {error}");
    }
}

fn bench_history(values: &[&str]) -> Result<BenchHistoryArgs, String> {
    match parse_native_v2_args(args(&[&["bench", "history"], values].concat())) {
        Ok(NativeV2CliCommand::Bench(BenchCommand::History(history))) => Ok(history),
        Ok(command) => panic!("{command:?}"),
        Err(error) => Err(error.to_string()),
    }
}

fn bench_compare(values: &[&str]) -> Result<BenchCompareArgs, String> {
    match parse_native_v2_args(args(&[&["bench", "compare"], values].concat())) {
        Ok(NativeV2CliCommand::Bench(BenchCommand::Compare(compare))) => Ok(compare),
        Ok(command) => panic!("{command:?}"),
        Err(error) => Err(error.to_string()),
    }
}

#[test]
fn bench_history_takes_a_scenario() {
    let expected = |experiment: Option<&str>, tag: Option<(&str, &str)>| BenchHistoryArgs {
        scenario: "fix".to_owned(),
        experiment: experiment.map(str::to_owned),
        tag: tag.map(|(key, value)| (key.to_owned(), value.to_owned())),
        as_text: false,
    };
    for (options, arguments) in [
        (&[][..], expected(None, None)),
        (
            &["--experiment", "terser prompt"],
            expected(Some("terser prompt"), None),
        ),
        (&["--tag", "build=1"], expected(None, Some(("build", "1")))),
        (
            &["--tag", "flags=a=b"],
            expected(None, Some(("flags", "a=b"))),
        ),
        (&["--tag", "build="], expected(None, Some(("build", "")))),
        (
            &["--experiment", "terse", "--tag", "build=1"],
            expected(Some("terse"), Some(("build", "1"))),
        ),
    ] {
        for (format, as_text) in [(&[][..], false), (&["--as-text"], true)] {
            let parsed = bench_history(&[&["fix"], options, format].concat());
            let arguments = BenchHistoryArgs {
                as_text,
                ..arguments.clone()
            };
            assert_eq!(parsed.assert_value(), arguments);
        }
    }
    for arguments in [&[][..], &["../fix"]] {
        let error = bench_history(arguments).assert_error();
        assert!(error.contains("<SCENARIO>"), "{arguments:?}: {error}");
    }
    for (options, option) in [
        (&["--experiment", ""][..], "--experiment"),
        (&["--tag", "key"], "--tag"),
        (&["--tag", "=value"], "--tag"),
        (&["--tag", "a=1", "--tag", "b=2"], "--tag"),
    ] {
        let error = bench_history(&[&["fix"], options].concat()).assert_error();
        assert!(error.contains(option), "{options:?}: {error}");
    }
}

#[test]
fn bench_compare_looks_back_seven_days_unless_told_otherwise() {
    let expected = |experiment: Option<&str>, window| BenchCompareArgs {
        scenario: "fix".to_owned(),
        experiment: experiment.map(str::to_owned),
        window,
        as_text: false,
    };
    for (options, arguments) in [
        (&[][..], expected(None, 7)),
        (&["--window", "1"], expected(None, 1)),
        (
            &["--window", "18446744073709551615"],
            expected(None, u64::MAX),
        ),
        (
            &["--experiment", "terser prompt"],
            expected(Some("terser prompt"), 7),
        ),
    ] {
        for (format, as_text) in [(&[][..], false), (&["--as-text"], true)] {
            let parsed = bench_compare(&[&["fix"], options, format].concat());
            let arguments = BenchCompareArgs {
                as_text,
                ..arguments.clone()
            };
            assert_eq!(parsed.assert_value(), arguments);
        }
    }
}

#[test]
fn bench_history_and_compare_have_no_json_option() {
    for formats in [
        &["--json"][..],
        &["--json", "--as-text"],
        &["--as-text", "--json"],
    ] {
        let arguments = [&["fix"][..], formats].concat();
        for error in [
            bench_history(&arguments).assert_error(),
            bench_compare(&arguments).assert_error(),
        ] {
            let expected = "unexpected argument '--json'";
            assert!(error.contains(expected), "{formats:?}: {error}");
        }
    }
}

#[test]
fn bench_compare_rejects_malformed_names_and_windows() {
    for (arguments, option) in [
        (&[][..], "<SCENARIO>"),
        (&["a/b"], "<SCENARIO>"),
        (&["fix", "--experiment="], "--experiment"),
        (&["fix", "--experiment", "two\nlines"], "--experiment"),
        (&["fix", "--window", "0"], "--window"),
        (&["fix", "--window=-1"], "--window"),
        (&["fix", "--window", "week"], "--window"),
    ] {
        let error = bench_compare(arguments).assert_error();
        assert!(error.contains(option), "{arguments:?}: {error}");
    }
}
