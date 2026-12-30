//! `zeroshot bench` against real temporary repositories.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use openengine_cluster_testkit::assertions::AssertValue;
use openengine_cluster_testkit::fixture::TemporaryDirectory;
use serde_json::{Value, json};

const MISSING_COMMIT: &str = "1234567890123456789012345678901234567890";

struct Repository {
    _directory: TemporaryDirectory,
    root: PathBuf,
}

impl Repository {
    fn new() -> Self {
        let directory = TemporaryDirectory::for_test("zeroshot-bench");
        let root = fs::canonicalize(directory.as_path())
            .assert_value()
            .join("checkout");
        fs::create_dir(&root).assert_value();
        let repository = Self {
            _directory: directory,
            root,
        };
        repository.git(&["init", "--quiet", "--initial-branch=main"]);
        repository
    }

    /// A repository whose second commit can be replayed.
    fn with_change(message: &str) -> (Self, String, String) {
        let repository = Self::new();
        let start = repository.commit("start");
        let change = repository.commit(message);
        (repository, start, change)
    }

    fn git(&self, arguments: &[&str]) -> String {
        git(&self.root, arguments)
    }

    fn commit(&self, message: &str) -> String {
        self.git(&[
            "commit",
            "--quiet",
            "--allow-empty",
            "--allow-empty-message",
            "--message",
            message,
        ]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn bench(&self, arguments: &[&str]) -> Output {
        bench(&self.root, arguments)
    }

    fn add(&self, arguments: &[&str]) -> Value {
        let mut command = vec!["add-scenario", "--from-commit"];
        command.extend(arguments);
        succeeded(&self.bench(&command))
    }

    fn refused(&self, arguments: &[&str]) -> String {
        let mut command = vec!["add-scenario", "--from-commit"];
        command.extend(arguments);
        failed(&self.bench(&command))
    }

    fn list(&self) -> Vec<Value> {
        let listed = succeeded(&self.bench(&["list"]));
        listed["scenarios"].as_array().assert_value().clone()
    }

    fn set_upstream(&self, remote: &str) {
        self.git(&["config", "branch.main.remote", remote]);
        self.git(&["config", "branch.main.merge", "refs/heads/main"]);
    }

    /// Adds a scenario and checks the repository it prints and stores.
    fn assert_repository(&self, change: &str, name: &str, expected: Option<&str>) {
        let added = self.add(&[change, "--name", name]);
        assert_eq!(added.get("repository"), Some(&json!(expected)), "{name}");
        let scenario = self.scenario(name);
        let stored = scenario.get("repository").and_then(Value::as_str);
        assert_eq!(stored, expected, "{name}");
        assert_eq!(scenario.get("repository").is_some(), expected.is_some());
        for text in [added, scenario] {
            assert!(!text.to_string().contains("hunter2"), "{name}: {text}");
        }
    }

    fn scenario_path(&self, name: &str) -> PathBuf {
        self.root
            .join(".zeroshot/benchmarks")
            .join(format!("{name}.json"))
    }

    fn scenario(&self, name: &str) -> Value {
        read(&self.scenario_path(name))
    }

    fn write_scenario(&self, name: &str, contents: &str) {
        let path = self.scenario_path(name);
        fs::create_dir_all(path.parent().assert_value()).assert_value();
        fs::write(path, contents).assert_value();
    }

    /// Writes a scenario that is valid except for `fields`; a null field is left out.
    fn write_variant(&self, name: &str, start: &str, fields: Value) {
        let mut scenario = json!({
            "schema": "zeroshot.benchmark-scenario/v1",
            "startCommit": start,
            "input": {"task": "Repeat this"},
        });
        for (field, value) in fields.as_object().assert_value() {
            let object = scenario.as_object_mut().assert_value();
            if value.is_null() {
                object.remove(field);
            } else {
                object.insert(field.clone(), value.clone());
            }
        }
        self.write_scenario(name, &scenario.to_string());
    }

    /// The problem of the only scenario in this repository after writing one variant.
    fn problem(&self, start: &str, fields: Value) -> String {
        self.write_variant("variant", start, fields);
        let scenarios = self.list();
        assert_eq!(scenarios.len(), 1, "{scenarios:?}");
        assert_eq!(scenarios[0]["valid"], false, "{scenarios:?}");
        scenarios[0]["problem"].as_str().assert_value().to_owned()
    }
}

/// Variables that would point a fixture at the caller's repository or configuration.
const CALLER_VARIABLES: [&str; 13] = [
    "ZEROSHOT_API_KEY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CEILING_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    "GIT_NAMESPACE",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG",
];

/// A test that needs one of the removed variables sets it on the returned command.
fn isolated(command: &mut Command) -> &mut Command {
    for variable in CALLER_VARIABLES {
        command.env_remove(variable);
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
}

fn git(directory: &Path, arguments: &[&str]) -> String {
    let output = isolated(&mut Command::new("git"))
        .current_dir(directory)
        .args(arguments)
        .output()
        .assert_value();
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .assert_value()
        .trim_end()
        .to_owned()
}

fn bench(directory: &Path, arguments: &[&str]) -> Output {
    isolated(&mut Command::new(env!("CARGO_BIN_EXE_zeroshot")))
        .current_dir(directory)
        .arg("bench")
        .args(arguments)
        .output()
        .assert_value()
}

/// Writes a decodable `runtime.json` and `graph.json` into `folder`.
fn write_definitions(folder: &Path) {
    let runtime = json!({
        "harness": "codex", "provider": "openai", "nodes": {"wait": {"kind": "request"}}
    });
    fs::write(folder.join("runtime.json"), runtime.to_string()).assert_value();
    let graph = Command::new(env!("CARGO_BIN_EXE_zeroshot"))
        .args(["template", "show", "single-worker"])
        .output()
        .assert_value();
    fs::write(folder.join("graph.json"), graph.stdout).assert_value();
}

fn succeeded(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).assert_value()
}

fn failed(output: &Output) -> String {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    String::from_utf8(output.stderr.clone()).assert_value()
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).assert_value()).assert_value()
}

fn assert_contains(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "missing {part:?} in: {text}");
    }
}

#[test]
fn add_writes_a_listed_scenario_and_nothing_else() {
    let (repository, start, change) = Repository::with_change("fix: a change");

    let added = repository.add(&[&change, "--name", "fix"]);

    let path = repository.scenario_path("fix");
    assert_eq!(
        added,
        json!({
            "name": "fix",
            "path": path,
            "repository": null,
            "startCommit": start,
            "referenceCommit": change,
        })
    );
    let contents = fs::read_to_string(&path).assert_value();
    assert!(contents.starts_with("{\n  \"schema\""), "{contents}");
    assert!(contents.ends_with("}\n"), "{contents}");
    assert_eq!(
        repository.scenario("fix"),
        json!({
            "schema": "zeroshot.benchmark-scenario/v1",
            "startCommit": start,
            "referenceCommit": change,
            "input": {"task": "fix: a change"},
        })
    );
    assert_eq!(
        repository.list(),
        [json!({"name": "fix", "startCommit": start, "valid": true})]
    );
    assert_eq!(
        repository.git(&["status", "--porcelain", "--untracked-files=all"]),
        "?? .zeroshot/benchmarks/fix.json"
    );
    assert_eq!(repository.git(&["rev-parse", "HEAD"]), change);
}

#[test]
fn a_merge_commit_starts_from_its_first_parent() {
    let repository = Repository::new();
    repository.commit("base");
    repository.git(&["switch", "--quiet", "--create", "feature"]);
    repository.commit("feature work");
    repository.git(&["switch", "--quiet", "main"]);
    let first_parent = repository.commit("main work");
    repository.git(&[
        "merge",
        "--quiet",
        "--no-ff",
        "--message",
        "merge",
        "feature",
    ]);

    let added = repository.add(&["HEAD", "--name", "merge"]);

    assert_eq!(added["startCommit"], first_parent.as_str());
}

#[test]
fn local_history_overrides_do_not_change_the_start_commit() {
    let repository = Repository::new();
    let grandparent = repository.commit("grandparent");
    let parent = repository.commit("parent");
    let change = repository.commit("change");

    let grafts = repository.root.join(".git/info/grafts");
    fs::write(&grafts, format!("{change} {grandparent}\n")).assert_value();
    let added = repository.add(&["HEAD", "--name", "graft"]);
    assert_eq!(added["startCommit"], parent.as_str());
    fs::remove_file(grafts).assert_value();

    repository.git(&["replace", "--graft", &change, &grandparent]);
    let added = repository.add(&["HEAD", "--name", "replacement"]);
    assert_eq!(added["startCommit"], parent.as_str());
}

#[test]
fn an_inherited_git_dir_does_not_select_another_repository() {
    let (repository, start, change) = Repository::with_change("change");
    let (foreign, _, _) = Repository::with_change("foreign change");

    let output = isolated(&mut Command::new(env!("CARGO_BIN_EXE_zeroshot")))
        .current_dir(&repository.root)
        .env("GIT_DIR", foreign.root.join(".git"))
        .args([
            "bench",
            "add-scenario",
            "--from-commit",
            "HEAD",
            "--name",
            "own",
        ])
        .output()
        .assert_value();

    let added = succeeded(&output);
    assert_eq!(added["referenceCommit"], change.as_str());
    assert_eq!(added["startCommit"], start.as_str());
}

#[test]
fn a_commit_without_an_available_parent_is_refused() {
    let (repository, start, _) = Repository::with_change("change");
    let error = repository.refused(&[&start]);
    assert_contains(
        &error,
        &["no parent", "choose a commit with a parent", "--unshallow"],
    );

    let shallow = repository.root.with_file_name("shallow");
    let origin = format!("file://{}", repository.root.display());
    let target = shallow.to_str().assert_value();
    repository.git(&["clone", "--quiet", "--depth=1", &origin, target]);
    let error = failed(&bench(&shallow, &["add-scenario", "--from-commit", "HEAD"]));
    assert_contains(&error, &["no parent", "--unshallow"]);
    assert!(!shallow.join(".zeroshot").exists());
}

#[test]
fn an_abbreviated_hash_is_stored_in_full_under_the_default_name() {
    let (repository, start, change) = Repository::with_change("change");

    let added = repository.add(&[&change[..8]]);

    let name = format!("commit-{}", &change[..12]);
    assert_eq!(added["name"], name.as_str());
    let scenario = repository.scenario(&name);
    assert_eq!(scenario["referenceCommit"], change.as_str());
    assert_eq!(scenario["startCommit"], start.as_str());
}

#[test]
fn a_revision_that_is_not_one_commit_is_refused_with_a_hint() {
    let (repository, _, _) = Repository::with_change("change");
    for revision in [
        MISSING_COMMIT,
        "unknown",
        "HEAD@{50}",
        "HEAD^{tree}",
        "--all",
        "^HEAD",
        "",
    ] {
        let error =
            failed(&repository.bench(&["add-scenario", &format!("--from-commit={revision}")]));
        assert_contains(&error, &["check the hash", "git fetch"]);
    }
    assert!(!repository.root.join(".zeroshot").exists());
}

#[test]
fn the_full_commit_message_is_the_default_input_despite_user_configuration() {
    let message = "fix: größere Änderung\n\nFirst line.\n\n- detail";
    let (repository, _, change) = Repository::with_change(message);
    for (key, value) in [
        ("log.showSignature", "true"),
        ("i18n.logOutputEncoding", "ISO-8859-1"),
        ("format.pretty", "oneline"),
        ("color.ui", "always"),
    ] {
        repository.git(&["config", key, value]);
    }

    repository.add(&[&change, "--name", "message"]);

    assert_eq!(
        repository.scenario("message")["input"],
        json!({"task": message})
    );
}

#[test]
fn a_message_above_the_usual_git_output_bound_is_kept_whole() {
    let message = format!("subject\n\n{}", "long line\n".repeat(4_000));
    let repository = Repository::new();
    repository.commit("start");
    let file = repository.root.with_file_name("message");
    fs::write(&file, &message).assert_value();
    let file = file.to_str().assert_value();
    repository.git(&["commit", "--quiet", "--allow-empty", "--file", file]);

    repository.add(&["HEAD", "--name", "long"]);

    assert_eq!(
        repository.scenario("long")["input"]["task"],
        message.trim_end()
    );
}

#[test]
fn an_input_file_is_embedded_and_replaces_an_empty_message() {
    let (repository, _, change) = Repository::with_change("");
    let error = repository.refused(&[&change, "--name", "empty"]);
    assert_contains(&error, &["is empty", "--input FILE"]);
    assert!(!repository.scenario_path("empty").exists());

    let folder = repository.root.join("inputs");
    fs::create_dir(&folder).assert_value();
    let input = json!({"task": "Do it", "limits": {"ratio": 0.1, "tags": ["a", null]}});
    fs::write(folder.join("run.json"), input.to_string()).assert_value();
    let arguments = [
        "add-scenario",
        "--from-commit",
        &change,
        "--name",
        "file",
        "--input",
        "run.json",
    ];
    succeeded(&bench(&folder, &arguments));
    assert_eq!(repository.scenario("file")["input"], input);

    fs::write(folder.join("run.json"), "{").assert_value();
    let error = failed(&bench(
        &folder,
        &[
            "add-scenario",
            "--from-commit",
            &change,
            "--input",
            "run.json",
        ],
    ));
    assert_contains(&error, &["input file run.json is not valid JSON"]);
}

#[test]
fn a_taken_name_leaves_the_existing_scenario_untouched() {
    let (repository, _, change) = Repository::with_change("change");
    repository.write_scenario("taken", "my own notes");

    let error = repository.refused(&[&change, "--name", "taken"]);

    assert_contains(
        &error,
        &["already exists", "another --name", "delete the file"],
    );
    assert_eq!(
        fs::read(repository.scenario_path("taken")).assert_value(),
        b"my own notes"
    );
}

#[test]
fn subfolders_and_linked_worktrees_use_their_checkout_root() {
    let (repository, _, change) = Repository::with_change("change");
    let folder = repository.root.join("src/deep");
    fs::create_dir_all(&folder).assert_value();
    succeeded(&bench(
        &folder,
        &["add-scenario", "--from-commit", &change, "--name", "sub"],
    ));
    assert!(repository.scenario_path("sub").is_file());
    assert!(!folder.join(".zeroshot").exists());

    let linked = repository.root.with_file_name("linked");
    let target = linked.to_str().assert_value();
    repository.git(&["worktree", "add", "--quiet", "--detach", target]);
    succeeded(&bench(
        &linked,
        &["add-scenario", "--from-commit", &change, "--name", "linked"],
    ));
    assert!(linked.join(".zeroshot/benchmarks/linked.json").is_file());
    assert!(!repository.scenario_path("linked").exists());
}

#[test]
fn the_repository_is_the_upstream_remote_or_the_only_usable_one() {
    let (repository, _, change) = Repository::with_change("change");
    let first = "https://example.invalid/team/first.git";
    let second = "git@example.invalid:team/second.git";

    repository.git(&["remote", "add", "origin", first]);
    repository.assert_repository(&change, "single", Some(first));

    repository.git(&["remote", "add", "fork", second]);
    repository.assert_repository(&change, "several", None);

    repository.set_upstream("fork");
    repository.assert_repository(&change, "upstream", Some(second));

    repository.git(&["switch", "--quiet", "--detach"]);
    repository.assert_repository(&change, "detached", None);
}

#[test]
fn an_unusable_upstream_remote_falls_back_and_never_reveals_credentials() {
    let (repository, _, change) = Repository::with_change("change");
    let secret = "https://user:hunter2@example.invalid/team/first.git";
    let usable = "https://example.invalid/team/second.git";
    repository.git(&["remote", "add", "origin", secret]);
    repository.set_upstream("origin");
    repository.assert_repository(&change, "secret-only", None);

    repository.git(&["remote", "add", "fork", usable]);
    for (name, upstream) in [
        ("secret", "origin"),
        ("removed", "gone"),
        ("secret-url", secret),
    ] {
        repository.set_upstream(upstream);
        repository.assert_repository(&change, name, Some(usable));
    }

    repository.git(&[
        "remote",
        "add",
        "third",
        "https://example.invalid/third.git",
    ]);
    repository.assert_repository(&change, "undecided", None);
}

#[test]
fn both_commands_need_a_checkout_and_a_working_git() {
    let folder = TemporaryDirectory::for_test("zeroshot-bench-plain");
    for arguments in [&["list"][..], &["add-scenario", "--from-commit", "HEAD"]] {
        let error = failed(&bench(folder.as_path(), arguments));
        assert_contains(&error, &["Git checkout", "inside the checkout"]);
    }

    let (repository, start, _) = Repository::with_change("change");
    repository.write_variant("valid", &start, json!({}));
    let output = isolated(&mut Command::new(env!("CARGO_BIN_EXE_zeroshot")))
        .current_dir(&repository.root)
        .env("PATH", folder.as_path())
        .args(["bench", "list"])
        .output()
        .assert_value();
    assert_contains(&failed(&output), &["could not run Git", "installed"]);
}

#[test]
fn list_is_empty_without_a_scenario_folder() {
    assert!(Repository::new().list().is_empty());
}

#[test]
fn list_reports_every_broken_scenario_beside_the_valid_ones() {
    let (repository, start, change) = Repository::with_change("change");
    repository.write_variant("a-valid", &start, json!({}));
    repository.write_variant("b-unknown", &start, json!({"grpah": "graph.json"}));
    // A later version may add fields; the version is the problem to report.
    repository.write_variant(
        "c-version",
        &start,
        json!({"schema": "zeroshot.benchmark-scenario/v2", "grader": {}}),
    );
    repository.write_variant("d-commit", MISSING_COMMIT, json!({}));
    repository.write_scenario("e-malformed", "{\"schema\":");
    repository.write_variant(
        "f-both",
        &start,
        json!({"graph": "g.json", "profile": "team"}),
    );
    repository.write_variant("g-graph", &start, json!({"graph": "g.json"}));
    repository.write_variant("h.dotted", &start, json!({}));
    repository.write_variant("i-valid", &start, json!({"referenceCommit": change}));
    repository.write_scenario("j-list", "[]");
    fs::write(
        repository.scenario_path("a-valid").with_extension("txt"),
        "note",
    )
    .assert_value();

    let scenarios = repository.list();

    let expected: &[(&str, Option<&str>, &[&str])] = &[
        ("a-valid", Some(&start), &[]),
        (
            "b-unknown",
            Some(&start),
            &["grpah", "remove the field or correct its spelling"],
        ),
        (
            "c-version",
            Some(&start),
            &[
                "unsupported",
                "/v2",
                "`zeroshot update`",
                "`zeroshot bench add-scenario`",
            ],
        ),
        (
            "d-commit",
            Some(MISSING_COMMIT),
            &[
                "not a commit in this repository",
                "git fetch --unshallow",
                "recreate",
            ],
        ),
        (
            "e-malformed",
            None,
            &["not valid JSON", "correct the file", "recreate"],
        ),
        (
            "f-both",
            Some(&start),
            &["exclude each other", "remove one"],
        ),
        (
            "g-graph",
            Some(&start),
            &["requires `runtimePlan`", "add `runtimePlan`"],
        ),
        (
            "h.dotted",
            Some(&start),
            &["invalid scenario name", "rename the file"],
        ),
        ("i-valid", Some(&start), &[]),
        ("j-list", None, &["unsupported", "found none"]),
    ];
    assert_eq!(scenarios.len(), expected.len(), "{scenarios:?}");
    for (scenario, (name, start, problem)) in scenarios.iter().zip(expected) {
        assert_eq!(scenario["name"], *name);
        assert_eq!(scenario["startCommit"], json!(start), "{scenario}");
        assert_eq!(scenario["valid"], problem.is_empty(), "{scenario}");
        match scenario.get("problem") {
            Some(text) => assert_contains(text.as_str().assert_value(), problem),
            None => assert!(problem.is_empty(), "{scenario}"),
        }
    }
}

#[test]
fn an_unreadable_start_commit_is_the_problem_of_its_scenario_alone() {
    let (repository, start, change) = Repository::with_change("change");
    repository.commit("later");
    repository.write_variant("corrupt", &change, json!({}));
    repository.write_variant("valid", &start, json!({}));
    let object = repository
        .root
        .join(".git/objects")
        .join(&change[..2])
        .join(&change[2..]);
    // Git stores loose objects read-only.
    fs::remove_file(&object).assert_value();
    fs::write(&object, "not an object").assert_value();

    let scenarios = repository.list();

    assert_eq!(scenarios.len(), 2, "{scenarios:?}");
    assert_eq!(scenarios[0]["name"], "corrupt");
    assert_eq!(scenarios[0]["startCommit"], change.as_str());
    assert_eq!(scenarios[0]["valid"], false);
    let problem = scenarios[0]["problem"].as_str().assert_value();
    let expected = ["could not look up", "Git reported", "`git fsck`"];
    assert_contains(problem, &expected);
    assert!(!problem.contains("not a commit"), "{problem}");
    assert_eq!(
        scenarios[1],
        json!({"name": "valid", "startCommit": start, "valid": true})
    );

    let error = repository.refused(&[&change]);
    assert_contains(&error, &expected);
}

#[test]
fn field_values_are_checked_with_a_hint() {
    let (repository, start, _) = Repository::with_change("change");
    let recreate = "recreate the scenario with `zeroshot bench add-scenario`";
    for (fields, parts) in [
        (
            json!({"startCommit": null}),
            ["missing field `startCommit`", recreate],
        ),
        (
            json!({"startCommit": "abc123"}),
            ["at /startCommit", recreate],
        ),
        (json!({"input": null}), ["missing field `input`", recreate]),
        (
            json!({"repository": "https://user:hunter2@example.invalid/a.git"}),
            ["at /repository", recreate],
        ),
        (
            json!({"profile": "team:fix"}),
            ["profile scope", "[SCOPE:]NAME"],
        ),
        (
            json!({"profile": "a b"}),
            ["invalid `profile`", "[SCOPE:]NAME"],
        ),
    ] {
        let problem = repository.problem(&start, fields);
        assert_contains(&problem, &parts);
        assert!(!problem.contains("hunter2"), "{problem}");
    }

    repository.git(&["tag", "--annotate", "--message", "tag", "v1", &start]);
    let tag = repository.git(&["rev-parse", "v1"]);
    let problem = repository.problem(&tag, json!({}));
    assert_contains(&problem, &["not itself a commit hash", &start, recreate]);
}

#[test]
fn named_files_must_be_decodable_files_of_the_checkout() {
    let (repository, start, _) = Repository::with_change("change");
    let hint = "relative to the checkout root";
    let absolute = repository.root.join("runtime.json");
    for path in [
        "../runtime.json",
        "a/../../runtime.json",
        "",
        absolute.to_str().assert_value(),
    ] {
        let problem = repository.problem(&start, json!({"runtimePlan": path}));
        assert_contains(&problem, &["`runtimePlan` must be a path inside", hint]);
    }
    let plan = json!({"runtimePlan": "bench/runtime.json"});
    let problem = repository.problem(&start, plan.clone());
    assert_contains(&problem, &["could not read runtime config file", hint]);

    fs::create_dir(repository.root.join("bench")).assert_value();
    let runtime = repository.root.join("bench/runtime.json");
    fs::write(&runtime, r#"{"harness": "codex"}"#).assert_value();
    assert_contains(
        &repository.problem(&start, plan.clone()),
        &["missing field", hint],
    );

    write_definitions(&repository.root.join("bench"));
    for fields in [
        plan,
        json!({"runtimePlan": "./bench/runtime.json", "profile": "org:team"}),
        json!({"runtimePlan": "bench/runtime.json", "graph": "bench/graph.json"}),
    ] {
        repository.write_variant("variant", &start, fields);
        let scenarios = repository.list();
        assert_eq!(scenarios[0]["valid"], true, "{scenarios:?}");
    }

    let swapped = json!({"runtimePlan": "bench/runtime.json", "graph": "bench/runtime.json"});
    assert_contains(&repository.problem(&start, swapped), &["graph file", hint]);
}

#[cfg(unix)]
#[test]
fn named_files_must_not_leave_the_checkout_through_a_symbolic_link() {
    use std::os::unix::fs::symlink;

    let (repository, start, _) = Repository::with_change("change");
    let root = &repository.root;
    // The sibling's name starts with the checkout's, which a text comparison would accept.
    let outside = root.with_file_name("checkout-outside");
    let inside = root.join("inside");
    for folder in [&outside, &inside] {
        fs::create_dir(folder).assert_value();
        write_definitions(folder);
    }
    for (target, folder) in [(&outside, "out"), (&inside, "in")] {
        symlink(target, root.join(folder)).assert_value();
        for file in ["runtime.json", "graph.json"] {
            symlink(target.join(file), root.join(format!("{folder}-{file}"))).assert_value();
        }
    }

    for (field, fields) in [
        ("runtimePlan", json!({"runtimePlan": "out-runtime.json"})),
        ("runtimePlan", json!({"runtimePlan": "out/runtime.json"})),
        (
            "graph",
            json!({"graph": "out-graph.json", "runtimePlan": "inside/runtime.json"}),
        ),
        (
            "graph",
            json!({"graph": "out/graph.json", "runtimePlan": "inside/runtime.json"}),
        ),
    ] {
        assert_contains(
            &repository.problem(&start, fields),
            &[
                &format!("`{field}` leads outside the checkout"),
                "store the file in the checkout",
                "relative to the checkout root",
            ],
        );
    }

    for fields in [
        json!({"runtimePlan": "in-runtime.json", "graph": "in-graph.json"}),
        json!({"runtimePlan": "in/runtime.json", "graph": "in/graph.json"}),
    ] {
        repository.write_variant("variant", &start, fields);
        let scenarios = repository.list();
        assert_eq!(scenarios[0]["valid"], true, "{scenarios:?}");
    }
}
