use super::*;

fn bench_add(values: &[&str]) -> Result<NativeV2CliCommand, NativeV2CliError> {
    let mut arguments = vec!["bench", "add"];
    arguments.extend(values);
    parse_native_v2_args(args(&arguments))
}

#[test]
fn bench_add_takes_a_commit_and_optional_name_and_input() {
    assert_eq!(
        bench_add(&["--from-commit", "abc123"]).assert_value(),
        NativeV2CliCommand::Bench(BenchCommand::Add {
            from_commit: "abc123".to_owned(),
            name: None,
            input: None,
        })
    );
    assert_eq!(
        bench_add(&[
            "--from-commit",
            "abc123",
            "--name",
            "Fix_1-a",
            "--input",
            "in.json"
        ])
        .assert_value(),
        NativeV2CliCommand::Bench(BenchCommand::Add {
            from_commit: "abc123".to_owned(),
            name: Some("Fix_1-a".to_owned()),
            input: Some(PathBuf::from("in.json")),
        })
    );
}

#[test]
fn bench_add_requires_a_commit() {
    let error = bench_add(&["--name", "fix"]).assert_error().to_string();
    assert!(error.contains("--from-commit <SHA>"), "{error}");
}

#[test]
fn bench_add_limits_names_to_safe_file_and_branch_components() {
    let longest = "a".repeat(64);
    assert!(bench_add(&["--from-commit", "abc123", "--name", &longest]).is_ok());

    let too_long = "a".repeat(65);
    for name in ["", "a.b", "a/b", "..", "a b", "_a", "-a", "ä", &too_long] {
        let option = format!("--name={name}");
        let error = bench_add(&["--from-commit", "abc123", &option])
            .assert_error()
            .to_string();
        assert!(error.contains("--name"), "{name:?}: {error}");
    }
}

#[test]
fn bench_list_takes_no_options() {
    assert_eq!(
        parse_native_v2_args(args(&["bench", "list"])).assert_value(),
        NativeV2CliCommand::Bench(BenchCommand::List)
    );
    assert!(parse_native_v2_args(args(&["bench", "list", "--json"])).is_err());
}
