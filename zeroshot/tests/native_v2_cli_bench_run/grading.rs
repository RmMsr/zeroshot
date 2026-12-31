//! `bench run` of a scenario with a grader.
use std::fs;
use std::path::PathBuf;

use openengine_cluster_testkit::assertions::AssertValue;
use openengine_cluster_testkit::fixture::write_executable;
use serde_json::{Value, json};

use super::conditions::{expected, sorted_digest, this_host};
use super::delivery::Published;
use super::fixture::{Fixture, LATER_WORK, Stored, runtime};
use super::refusals::{assert_contains, delivering_graph};
use super::untouched;

const TASK: &str = "Write added.txt";

/// The agent changes the project. In the checkout of a grader it finds that change and reviews it.
const WORK_AND_REVIEW: &str = r#"
if ! test -e added.txt; then echo 'made by the agent' > added.txt; exit 0; fi
git diff "$(git rev-parse HEAD~1)" HEAD > "$RECORD/reviewed"
finding() { printf '{"severity":"%s","title":"t","body":"b"}' "$1"; }
printf '{"findings":[%s,%s,%s,%s]}' "$(finding low)" "$(finding high)" "$(finding low)" \
    "$(finding medium)" > "$RECORD/answer-$TURN"
"#;

/// A command that waits for ever, together with a child process of its own.
pub(super) fn held(fixture: &Fixture, marker: &str) -> Value {
    let record = fixture.path("record");
    let record = record.display();
    shell(&format!(
        "sleep 600 & echo $! > '{record}/child-{marker}'; touch '{record}/{marker}'; wait"
    ))
}

pub(super) fn check(command: &[&str]) -> Value {
    json!({"kind": "check", "command": command})
}

pub(super) fn shell(commands: &str) -> Value {
    check(&["sh", "-euc", commands])
}

/// The documented example, unchanged, as the grader of a measured run that takes a task.
pub(super) fn reviewed(fixture: &Fixture) -> Value {
    let assets = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../docs/assets/benchmark-review"
    );
    for name in ["review.graph.json", "review.runtime.json"] {
        let source = PathBuf::from(assets).join(name);
        fs::copy(source, fixture.repository.join(name)).assert_value();
    }
    let input = json!({"kind": "record", "fields": {
        "task": {"required": true, "type": {"kind": "string"}}}});
    let mut graph = fixture.read("graph.json");
    graph["initialInput"] = input.clone();
    graph["root"]["state"] = input.clone();
    graph["root"]["children"][1]["state"] = input;
    fixture.write("graph.json", &graph);
    let grader = json!({
        "kind": "review", "graph": "review.graph.json", "runtimePlan": "review.runtime.json"});
    fixture.scenario("fix", json!({"input": {"task": TASK}, "grader": grader}));
    fixture.agent(WORK_AND_REVIEW);
    grader
}

fn graded_by(grader: &Value) -> Fixture {
    let fixture = Fixture::new();
    fixture.scenario("fix", json!({"grader": grader}));
    fixture
}

/// The only grading of a sample.
fn only_grading(sample: &Value) -> &Value {
    let gradings = sample["gradings"].as_array().assert_value();
    assert_eq!(gradings.len(), 1, "{sample}");
    &gradings[0]
}

pub(super) fn assert_nothing_left(fixture: &Fixture) {
    assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new());
}

pub(super) fn retry(stored: &Stored) -> String {
    format!("zeroshot bench grade {}", stored.text("id"))
}

#[test]
fn a_check_sees_the_result_and_nothing_that_the_run_left_behind() {
    let fixture = Published::new().fixture;
    let record = fixture.path("record");
    let look = format!(
        "echo to stdout; echo to stderr >&2; cat
         test \"$(cat added.txt)\" = done
         test ! -e build.log
         test -z \"$(git status --porcelain --ignored)\"
         RECORD='{}'
         git cat-file --batch-all-objects --batch > \"$RECORD/contents\"
         git for-each-ref --format='%(refname)' > \"$RECORD/refs\"
         git remote > \"$RECORD/remotes\"
         git log --format=%H > \"$RECORD/history\"
         git show --no-patch --format='%an %ae %cn %ce %B' > \"$RECORD/commit\"
         env > \"$RECORD/environment\"",
        record.display()
    );
    let grader = shell(&look);
    fixture.scenario("fix", json!({"grader": grader}));
    fixture.agent(
        "echo '*.log' > .gitignore; echo noise > build.log; echo done > added.txt
         git tag left-behind; git stash list",
    );
    let before = untouched(&fixture);

    let stored = fixture.sampled(&[]);

    assert_eq!(untouched(&fixture), before);
    let grading = only_grading(&stored.sample);
    let conditions = json!({
        "zeroshotVersion": env!("CARGO_PKG_VERSION"),
        "target": "local",
        "command": grader["command"],
    });
    assert_eq!(
        *grading,
        json!({
            "id": grading["id"],
            "startedAt": grading["startedAt"],
            "kind": "check",
            "conditions": conditions,
            "fingerprint": sorted_digest(&conditions),
            "host": this_host(&fixture),
            "wallTimeMs": grading["wallTimeMs"],
            "tokenUsage": {
                "inputTokens": 0,
                "outputTokens": 0,
                "cacheReadInputTokens": 0,
                "cacheCreationInputTokens": 0,
                "complete": true,
            },
            "result": {"status": "passed", "exitCode": 0},
        })
    );
    assert!(grading["wallTimeMs"].as_u64() > Some(0), "{grading}");
    assert!(grading["startedAt"].as_u64() > stored.sample["startedAt"].as_u64());
    assert_contains(&stored.errors, &["to stdout\n", "to stderr\n"]);
    assert_eq!(fixture.recorded("refs"), "refs/heads/main\n");
    assert_eq!(fixture.recorded("remotes"), "");
    let history = fixture.recorded("history");
    let history: Vec<_> = history.lines().collect();
    let root = fixture.git(&["rev-parse", &format!("{}^", fixture.start)]);
    assert_eq!(history[1..], [fixture.start.as_str(), &root]);
    let contents = fs::read(record.join("contents")).assert_value();
    assert!(!String::from_utf8_lossy(&contents).contains(LATER_WORK));
    // The commit does not tell a reviewer that this is a benchmark.
    let commit = fixture.recorded("commit").to_lowercase();
    assert!(
        !commit.contains("bench") && !commit.contains("test@"),
        "{commit}"
    );
    let environment = fixture.recorded("environment");
    for hidden in ["OPENAI_API_KEY", "local-declared-key", "ZEROSHOT_"] {
        assert!(!environment.contains(hidden), "{environment}");
    }
    assert_nothing_left(&fixture);
}

#[test]
fn a_grader_gets_exactly_the_files_of_the_result() {
    let fixture = Fixture::new();
    let tree = fixture.path("record/tree");
    let look = format!(
        "test -z \"$(git status --porcelain)\"; test -x run.sh; test ! -e seed.txt
         git rev-parse 'HEAD^{{tree}}' > '{}'",
        tree.display()
    );
    fixture.scenario("fix", json!({"grader": shell(&look)}));
    fixture.agent(
        "printf 'a\\000b\\r\\n' > data.bin; echo x > run.sh; chmod +x run.sh; rm seed.txt
         printf '*.txt text eol=crlf\\n' > .gitattributes
         printf 'one  \\r\\ntwo\\r\\n\\r\\n' > lines.txt; printf 'no end' > 'a name.md'",
    );

    let stored = fixture.sampled(&[]);

    let result = &only_grading(&stored.sample)["result"];
    assert_eq!(result["status"], "passed", "{}", stored.errors);
    let branch = format!("{}^{{tree}}", stored.text("branch"));
    let expected = fixture.git(&["rev-parse", &branch]);
    assert_eq!(fixture.recorded("tree").trim(), expected);
}

#[test]
fn settings_of_git_do_not_change_the_graded_files() {
    let mut fixture = Fixture::new();
    fixture.start = fixture.commit("lines", "lines.txt", "1\n2\n3\n4\n");
    let tree = fixture.path("record/tree");
    let look = format!("git rev-parse 'HEAD^{{tree}}' > '{}'", tree.display());
    fixture.scenario("fix", json!({"grader": shell(&look)}));
    fixture.agent("printf '1\\n2\\nnew  \\n3\\n4\\n' > lines.txt");
    let config = fixture.path("gitconfig");
    let settings = "[apply]\nwhitespace = fix\nignoreWhitespace = change\n[diff]\ncontext = 0\n";
    fs::write(&config, settings).assert_value();
    for (name, value) in [
        ("GIT_DIFF_OPTS", "-u0"),
        ("GIT_CONFIG_GLOBAL", config.to_str().assert_value()),
    ] {
        let output = fixture
            .command(&["bench", "run", "fix"])
            .env(name, value)
            .output()
            .assert_value();

        let stored = Stored::printed(&output);

        let patch = fs::read_to_string(stored.patch()).assert_value();
        assert_contains(&patch, &["\n 2\n+new  \n 3\n"]);
        let branch = format!("{}^{{tree}}", stored.text("branch"));
        let expected = fixture.git(&["rev-parse", &branch]);
        assert_eq!(fixture.recorded("tree").trim(), expected, "{name}");
    }
}

#[test]
fn a_check_named_by_its_path_is_the_one_of_the_result() {
    let fixture = graded_by(&check(&["./check.sh"]));
    // Neither the folder of the command nor the user's checkout is the graded one.
    let folder = fixture.repository.join("folder");
    fs::create_dir(&folder).assert_value();
    for own in [&fixture.repository, &folder] {
        write_executable(&own.join("check.sh"), b"#!/bin/sh\nexit 9\n", 0o755).assert_value();
    }
    fixture.agent("printf '#!/bin/sh\\nexit 4\\n' > check.sh; chmod +x check.sh");

    let output = fixture
        .command(&["bench", "run", "fix"])
        .current_dir(&folder)
        .output()
        .assert_value();

    let stored = Stored::printed(&output);
    let grading = only_grading(&stored.sample);
    let result = json!({"status": "failed", "exitCode": 4});
    assert_eq!(grading["result"], result);
    assert_eq!(grading["conditions"]["command"], json!(["./check.sh"]));
}

#[test]
fn a_failed_check_is_a_completed_grading() {
    let fixture = graded_by(&shell("exit 3"));
    let stored = fixture.sampled(&[]);
    let result = &only_grading(&stored.sample)["result"];
    assert_eq!(*result, json!({"status": "failed", "exitCode": 3}));
    assert_nothing_left(&fixture);
}

#[test]
fn a_review_counts_its_findings_apart_from_the_measured_run() {
    let fixture = Published::new().fixture;
    reviewed(&fixture);
    let before = untouched(&fixture);

    let stored = fixture.sampled(&[]);

    assert_eq!(untouched(&fixture), before);
    let sample = &stored.sample;
    let grading = only_grading(sample);
    let result = json!({"status": "reviewed", "high": 1, "medium": 1, "low": 2});
    assert_eq!(grading["result"], result, "{}", stored.errors);
    assert_eq!(grading["kind"], "review");
    assert_eq!(grading["tokenUsage"]["inputTokens"], 100);
    let conditions = &grading["conditions"];
    assert_eq!(grading["fingerprint"], json!(sorted_digest(conditions)));
    assert_eq!(conditions["delivery"], "local");
    let reviewer = json!({"reviewer": {
        "harness": "codex", "harnessVersion": "0.155.0", "provider": "openai",
        "model": "gpt-6.1-sol", "resolvedModels": null, "effort": "high"}});
    assert_eq!(conditions["nodes"], reviewer);
    let postmortem = &conditions["runtimePlan"]["plan"]["globalAgents"]["postmortem"];
    assert_eq!(postmortem["enabled"], false);

    // The sample says nothing of the grader anywhere else.
    assert_eq!(sample["conditions"], expected(&fixture));
    assert_eq!(sample["executions"], 1);
    assert_eq!(sample["tokenUsage"]["inputTokens"], 100);
    assert_eq!(sample["nodes"].as_array().map(Vec::len), Some(1));
    assert_ne!(grading["runId"], sample["runId"]);

    // It learns the task and the two commits, but not how the project solved the task.
    let prompt = fixture.recorded("prompt-2");
    assert_contains(&prompt, &[TASK, &fixture.start]);
    assert!(!prompt.contains(&fixture.reference), "{prompt}");
    assert_contains(&fixture.recorded("reviewed"), &["+made by the agent"]);
    let run = grading["runId"].as_str().assert_value();
    let status = fixture.zeroshot(&["status", run]);
    let status = String::from_utf8(status.stdout).assert_value();
    assert_contains(&status, &["Grade benchmark fix", "\"findings\""]);
    assert_nothing_left(&fixture);
    fixture.assert_no_process_left();
}

#[test]
fn a_failed_run_is_graded_and_a_warm_up_is_not() {
    let fixture = Fixture::new();
    let record = fixture.path("record");
    let count = format!("cat added.txt; echo once >> '{}/checks'", record.display());
    fixture.scenario("fix", json!({"grader": shell(&count)}));
    fixture.agent("echo partial > added.txt; exit 1");

    let stored = fixture.sampled(&["--warmup"]);

    stored.assert_failed("worker_failed");
    assert_eq!(only_grading(&stored.sample)["result"]["status"], "passed");
    assert_eq!(fixture.recorded("checks"), "once\n");
}

#[test]
fn a_grader_that_fails_keeps_the_sample() {
    let fixture = Fixture::new();
    reviewed(&fixture);
    fixture.agent("test ! -e added.txt; echo result > added.txt");

    let stored = Stored::incomplete(&fixture.bench_run(&["fix"]));

    let grading = only_grading(&stored.sample);
    let result = json!({"status": "not_graded", "reason": "review_failed"});
    assert_eq!(grading["result"], result);
    assert!(grading["wallTimeMs"].as_u64() > Some(0), "{grading}");
    assert_eq!(stored.sample["outcome"]["status"], "succeeded");
    assert_contains(&stored.errors, &["review_failed", &retry(&stored)]);
    assert_nothing_left(&fixture);
}

#[test]
fn a_check_that_cannot_start_keeps_the_sample() {
    // The run could have created this program, so it is not refused before.
    let fixture = graded_by(&check(&["./absent"]));
    let stored = Stored::incomplete(&fixture.bench_run(&["fix"]));
    let result = &only_grading(&stored.sample)["result"];
    assert_eq!(result["status"], "not_graded");
    assert_contains(&stored.errors, &["could not start", &retry(&stored)]);
    assert_nothing_left(&fixture);
}

#[test]
fn an_interrupt_during_a_check_keeps_the_sample() {
    let fixture = Fixture::new();
    fixture.scenario("fix", json!({"grader": held(&fixture, "checking")}));
    let started = fixture.started(&[], "checking");

    started.interrupt();
    let stored = Stored::incomplete(&started.finish());

    assert_interrupted(&fixture, &stored);
}

#[test]
fn an_interrupt_during_a_review_keeps_the_sample() {
    let fixture = Fixture::new();
    reviewed(&fixture);
    fixture.agent(
        "if ! test -e added.txt; then echo result > added.txt; exit 0; fi
         sleep 600 & echo $! > \"$RECORD/child-$TURN\"; touch \"$RECORD/reviewing\"; wait",
    );
    let started = fixture.started(&[], "reviewing");

    started.interrupt();
    let stored = Stored::incomplete(&started.finish());

    assert_interrupted(&fixture, &stored);
}

fn assert_interrupted(fixture: &Fixture, stored: &Stored) {
    let result = &only_grading(&stored.sample)["result"];
    assert_eq!(
        *result,
        json!({"status": "not_graded", "reason": "interrupted"})
    );
    assert_eq!(stored.sample["outcome"]["status"], "succeeded");
    assert_contains(&stored.errors, &["interrupted", &retry(stored)]);
    assert_nothing_left(fixture);
    fixture.assert_no_process_left();
}

#[test]
fn an_interrupted_run_is_not_graded() {
    let fixture = graded_by(&shell("exit 0"));
    fixture.agent("touch \"$RECORD/held\"; sleep 600");
    let started = fixture.started(&[], "held");

    started.interrupt();
    let stored = Stored::printed(&started.finish());

    stored.assert_failed("force_stopped");
    assert_eq!(stored.sample.get("gradings"), None);
    assert_contains(&stored.errors, &["was not graded", &retry(&stored)]);
}

#[test]
fn a_rejected_push_does_not_prevent_the_grading() {
    let published = Published::new();
    let fixture = &published.fixture;
    published.before_receiving("exit 1");
    fixture.scenario("fix", json!({"grader": shell("exit 0")}));

    let stored = Stored::incomplete(&fixture.bench_run(&["fix", "--push"]));

    assert_eq!(only_grading(&stored.sample)["result"]["status"], "passed");
    assert_contains(&stored.errors, &["the delivery is incomplete"]);

    // Both problems are told.
    fixture.scenario("fix", json!({"grader": check(&["./absent"])}));
    let stored = Stored::incomplete(&fixture.bench_run(&["fix", "--push"]));
    let parts = [
        "the delivery is incomplete",
        "could not start",
        &retry(&stored),
    ];
    assert_contains(&stored.errors, &parts);
}

#[test]
fn a_result_that_was_not_collected_is_not_graded() {
    let fixture = graded_by(&shell("exit 0"));
    fixture.agent("rm -rf .git; echo kept > added.txt");
    let stored = Stored::incomplete(&fixture.bench_run(&["fix"]));
    assert_eq!(stored.sample.get("gradings"), None);

    let output = fixture.zeroshot(&["bench", "grade", stored.text("id")]);
    assert!(!output.status.success(), "{output:?}");
    assert_contains(
        &String::from_utf8_lossy(&output.stderr),
        &["no result to grade", "zeroshot bench run fix"],
    );
}

#[test]
fn an_unusable_check_is_refused_before_anything_starts() {
    let fixture = graded_by(&check(&["no-such-program", "x"]));
    let problem = fixture.refused(&["fix", "--warmup"]);
    assert_contains(&problem, &["grader", "\"no-such-program\"", "`command`"]);
}

#[test]
fn an_unusable_review_is_refused_before_anything_starts() {
    let fixture = Fixture::new();
    let deliveries = delivering_graph(&fixture);
    let grader = reviewed(&fixture);
    let graph = fixture.read("review.graph.json");
    let plan = fixture.read("review.runtime.json");

    let mut other_output = graph.clone();
    let severity = "/root/children/1/otherwise/output/fields/findings/required";
    *other_output.pointer_mut(severity).assert_value() = json!(false);
    let mut other_input = graph.clone();
    for record in ["/initialInput", "/root/state", "/root/children/1/state"] {
        let field = &mut other_input.pointer_mut(record).assert_value()["fields"]["extra"];
        *field = json!({"required": true, "type": {"kind": "string"}});
    }
    let mut script = graph.clone();
    let step = &mut script["root"]["children"][0];
    step.as_object_mut().assert_value().remove("instructions");
    let mut effect = plan.clone();
    effect["nodes"]["reviewer"] = json!({
        "kind": "script", "command": ["true"],
        "effect": {"namespace": "billing.create-invoice", "keyField": "startCommit"}});
    let mut delivery_plan = runtime();
    delivery_plan["nodes"] = json!({"deliver": {"kind": "git_delivery"}});
    for (graph, plan, parts) in [
        (
            &deliveries,
            &delivery_plan,
            &["\"deliver\"", "grader", "`graph`"][..],
        ),
        (
            &other_output,
            &plan,
            &["\"reviewed\"", "`findings`", "`graph`"],
        ),
        (&other_input, &plan, &["`initialInput`", "`resultCommit`"]),
        (
            &script,
            &effect,
            &["\"reviewer\"", "external `effect`", "`runtimePlan`"],
        ),
        (&graph, &runtime(), &["reviewer"]),
    ] {
        fixture.write("review.graph.json", graph);
        fixture.write("review.runtime.json", plan);
        let problem = fixture.refused(&["fix", "--warmup"]);
        assert_contains(&problem, &["the `grader` of scenario fix"]);
        assert_contains(&problem, parts);
    }

    fs::remove_file(fixture.repository.join("review.graph.json")).assert_value();
    let listed = fixture.zeroshot(&["bench", "list"]);
    let listed: Value = serde_json::from_slice(&listed.stdout).assert_value();
    let problem = listed["scenarios"][0]["problem"].as_str().assert_value();
    assert_contains(
        problem,
        &["grader", grader["graph"].as_str().assert_value()],
    );
    assert_contains(&fixture.refused(&["fix"]), &[problem]);
}

#[test]
fn a_review_without_its_harness_is_refused_before_anything_starts() {
    let fixture = Fixture::new();
    reviewed(&fixture);
    let mut plan = fixture.read("review.runtime.json");
    plan["harness"] = json!("claude");
    plan["provider"] = json!("anthropic");
    fixture.write("review.runtime.json", &plan);
    // Whoever runs the tests may have the harness.
    let tools = fixture.path("tools");
    fs::create_dir(&tools).assert_value();
    let search = std::env::var_os("PATH").assert_value();
    let git = std::env::split_paths(&search).map(|folder| folder.join("git"));
    let git = git.into_iter().find(|git| git.is_file()).assert_value();
    std::os::unix::fs::symlink(git, tools.join("git")).assert_value();
    std::os::unix::fs::symlink(fixture.path("bin/codex"), tools.join("codex")).assert_value();

    let output = fixture
        .command(&["bench", "run", "fix"])
        .env("PATH", &tools)
        .output()
        .assert_value();

    assert!(!output.status.success(), "{output:?}");
    let problem = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_contains(&problem, &["the `grader` of scenario fix", "claude"]);
    assert_eq!(fixture.turns(), 0);
    assert_eq!(fixture.stored(), Vec::<PathBuf>::new());
}

#[test]
fn a_review_with_an_unsupported_harness_is_refused_before_anything_starts() {
    let fixture = Fixture::new();
    reviewed(&fixture);
    let mut plan = fixture.read("review.runtime.json");
    plan["harness"] = json!("claude");
    plan["provider"] = json!("anthropic");
    fixture.write("review.runtime.json", &plan);
    let old = b"#!/bin/sh\necho '1.0.0 (Claude Code)'\n";
    write_executable(&fixture.path("bin/claude"), old, 0o755).assert_value();

    let problem = fixture.refused(&["fix"]);

    let parts = ["the `grader` of scenario fix", "claude", "1.0.0"];
    assert_contains(&problem, &parts);
}

#[test]
fn a_review_needs_its_connections_before_anything_starts() {
    let fixture = Fixture::new();
    reviewed(&fixture);
    let mut plan = fixture.read("review.runtime.json");
    plan["nodes"]["reviewer"]["connections"] = json!({"review-login": ["REVIEW_TOKEN"]});
    fixture.write("review.runtime.json", &plan);

    let problem = fixture.refused(&["fix"]);
    let parts = [
        "the `grader` of scenario fix",
        "review-login",
        "zeroshot connection set",
    ];
    assert_contains(&problem, &parts);

    let exported = fixture
        .command(&["bench", "run", "fix"])
        .env("REVIEW_TOKEN", "private-value")
        .output()
        .assert_value();
    let stored = Stored::printed(&exported);
    let result = &only_grading(&stored.sample)["result"];
    assert_eq!(result["status"], "reviewed");

    fixture.save_connection("review-login", &json!({"REVIEW_TOKEN": "private-value"}));
    let output = fixture.zeroshot(&["bench", "grade", stored.text("id")]);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    assert!(!errors.contains("private-value"), "{errors}");
}
