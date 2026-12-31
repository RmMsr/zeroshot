//! `bench grade` of a sample that already exists.
use std::fs;
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use openengine_cluster_testkit::assertions::AssertValue;
use openengine_cluster_testkit::fixture::write_executable;
use serde_json::{Value, json};

use super::delivery::Published;
use super::fixture::{DEADLINE, Fixture, Stored, try_git};
use super::grading::{assert_nothing_left, check, held, reviewed, shell};
use super::refusals::assert_contains;
use super::untouched;

fn grade(fixture: &Fixture, arguments: &[&str]) -> Output {
    fixture.zeroshot(&[&["bench", "grade"], arguments].concat())
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The one document that the command prints.
fn printed(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).assert_value_with(&stderr(output))
}

fn graded(fixture: &Fixture, arguments: &[&str]) -> Value {
    let output = grade(fixture, arguments);
    assert!(output.status.success(), "{}", stderr(&output));
    printed(&output)
}

/// The command refuses to grade and changes nothing.
fn refused(fixture: &Fixture, arguments: &[&str]) -> String {
    let turns = fixture.turns();
    let output = grade(fixture, arguments);
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(fixture.turns(), turns);
    assert_nothing_left(fixture);
    stderr(&output)
}

fn record(stored: &Stored) -> Value {
    let record = fs::read(stored.folder.join("sample.json")).assert_value();
    serde_json::from_slice(&record).assert_value()
}

/// The sample as it was measured, with these gradings added.
fn with_gradings(stored: &Stored, gradings: &[&Value]) -> Value {
    let mut sample = stored.sample.clone();
    let mut all = sample["gradings"].as_array().cloned().unwrap_or_default();
    all.extend(gradings.iter().map(|grading| (*grading).clone()));
    sample["gradings"] = json!(all);
    sample
}

#[test]
fn the_grader_of_the_scenario_adds_a_grading_to_the_earlier_ones() {
    let published = Published::new();
    let fixture = &published.fixture;
    fixture.scenario("fix", json!({"grader": shell("test -e added.txt")}));
    let stored = fixture.sampled(&[]);
    let before = untouched(fixture);
    fixture.scenario("fix", json!({"grader": shell("exit 7")}));

    let answer = graded(fixture, &[stored.text("id")]);

    assert_eq!(untouched(fixture), before);
    assert_eq!(published.received(), Vec::<String>::new());
    let grading = &answer["grading"];
    let expected = json!({"status": "failed", "exitCode": 7});
    assert_eq!(grading["result"], expected);
    assert_eq!(
        answer,
        json!({"path": stored.folder, "sample": stored.text("id"), "grading": grading})
    );
    assert_eq!(record(&stored), with_gradings(&stored, &[grading]));
    assert_eq!(fixture.turns(), 1);
    assert_nothing_left(fixture);
}

#[test]
fn a_check_from_a_file_needs_no_scenario() {
    let fixture = Fixture::new();
    fixture.agent("true");
    let stored = fixture.sampled(&[]);
    let id = stored.text("id");
    assert_eq!(fs::metadata(stored.patch()).assert_value().len(), 0);
    assert_contains(&refused(&fixture, &[id]), &["no `grader`", "--grader FILE"]);
    fs::remove_file(fixture.repository.join(".zeroshot/benchmarks/fix.json")).assert_value();
    assert_contains(&refused(&fixture, &[id]), &["--grader FILE"]);

    // An empty patch leaves the start commit itself.
    let unchanged = format!("test \"$(git rev-parse HEAD)\" = {}", fixture.start);
    let mut gradings = Vec::new();
    for (grader, result) in [
        (
            shell(&unchanged),
            json!({"status": "passed", "exitCode": 0}),
        ),
        (
            shell("kill -9 $$"),
            json!({"status": "failed", "exitCode": null}),
        ),
    ] {
        fixture.write("grader.json", &grader);
        let answer = graded(&fixture, &[id, "--grader", "grader.json"]);
        assert_eq!(answer["grading"]["result"], result);
        assert_eq!(answer.get("differences"), None);
        gradings.push(answer["grading"].clone());
    }
    // The hint repeats the grader that was used, because there is no other one.
    for (option, value, repeated) in [
        ("--grader", "grader.json", "--grader grader.json"),
        ("--grader", "my grader.json", "--grader 'my grader.json'"),
        ("--like", id, &format!("--like {id}")),
    ] {
        if option == "--grader" {
            fixture.write(value, &check(&["./absent"]));
        }
        let output = grade(&fixture, &[id, option, value]);
        assert!(!output.status.success(), "{output:?}");
        let answer = printed(&output);
        assert_eq!(answer["grading"]["result"]["status"], "not_graded");
        let hint = format!("`zeroshot bench grade {id} {repeated}`");
        assert_contains(&stderr(&output), &["could not start", &hint]);
        gradings.push(answer["grading"].clone());
    }

    let gradings: Vec<_> = gradings.iter().collect();
    assert_eq!(record(&stored), with_gradings(&stored, &gradings));
}

#[test]
fn a_changed_task_prevents_a_review_but_no_check() {
    let fixture = Fixture::new();
    let grader = reviewed(&fixture);
    let stored = fixture.sampled(&[]);
    let id = stored.text("id");
    let scenario = |task: &str| {
        fixture.scenario("fix", json!({"input": {"task": task}, "grader": grader}));
    };
    scenario("Another task");
    fixture.write("grader.json", &grader);
    for arguments in [
        &[id][..],
        &[id, "--grader", "grader.json"],
        &[id, "--like", id],
    ] {
        let problem = refused(&fixture, arguments);
        assert_contains(&problem, &["has changed since", "--grader FILE"]);
    }
    fixture.write("grader.json", &shell("exit 0"));
    graded(&fixture, &[id, "--grader", "grader.json"]);
}

#[test]
fn a_recorded_review_is_repeated_and_its_differences_are_named() {
    let fixture = Fixture::new();
    reviewed(&fixture);
    let first = fixture.sampled(&[]);
    let second = fixture.sampled(&[]);
    let recorded = &first.sample["gradings"][0];
    // The recorded definitions are used, whatever has become of the files.
    for name in ["review.graph.json", "review.runtime.json"] {
        fs::remove_file(fixture.repository.join(name)).assert_value();
    }
    let arguments = [second.text("id"), "--like", first.text("id")];

    let same = graded(&fixture, &arguments);
    // Codex does not report its model, so nobody can tell whether it is still the same one.
    let unknown = json!({"part": "nodes.reviewer.resolvedModels", "recorded": null, "used": null});
    assert_eq!(same["differences"], json!([unknown]));
    assert_eq!(same["grading"]["conditions"], recorded["conditions"]);
    assert_eq!(same["grading"]["fingerprint"], recorded["fingerprint"]);
    assert_eq!(same["grading"]["result"], recorded["result"]);

    fixture.codex_version("0.156.0");
    let other = graded(&fixture, &arguments);
    assert_eq!(
        other["differences"],
        json!([{
            "part": "nodes.reviewer.harnessVersion",
            "recorded": "0.155.0",
            "used": "0.156.0",
        }, unknown])
    );
    assert_ne!(other["grading"]["fingerprint"], recorded["fingerprint"]);
    let gradings = [&same["grading"], &other["grading"]];
    assert_eq!(record(&second), with_gradings(&second, &gradings));
    assert_eq!(record(&first), first.sample);
    assert_nothing_left(&fixture);
}

#[test]
fn another_model_behind_the_alias_of_a_reviewer_is_named() {
    let fixture = Fixture::new();
    reviewed(&fixture);
    fixture.claude(("review.runtime.json", "reviewer"), "claude-opus-5-6");
    let stored = fixture.sampled(&[]);
    let recorded = &stored.sample["gradings"][0];
    let reviewer = &recorded["conditions"]["nodes"]["reviewer"];
    assert_eq!(reviewer["model"], "opus", "{}", stored.errors);
    assert_eq!(reviewer["resolvedModels"], json!(["claude-opus-5-6"]));
    // The review says nothing about the model of the measured run.
    let worker = &stored.sample["conditions"]["nodes"]["worker"];
    assert_eq!(worker["resolvedModels"], Value::Null);
    let id = stored.text("id");
    // The plan sets no effort, so the harness uses its default, which can differ between models.
    let default = json!({"state": "harness_default"});
    let effort = json!({"part": "nodes.reviewer.effort", "recorded": default, "used": default});

    let same = graded(&fixture, &[id, "--like", id]);
    assert_eq!(same["differences"], json!([]));
    assert_eq!(same["grading"]["fingerprint"], recorded["fingerprint"]);

    fixture.claude_model("claude-opus-5-7");
    let other = graded(&fixture, &[id, "--like", id]);
    assert_eq!(
        other["differences"],
        json!([effort, {
            "part": "nodes.reviewer.resolvedModels",
            "recorded": ["claude-opus-5-6"],
            "used": ["claude-opus-5-7"],
        }])
    );
    assert_ne!(other["grading"]["fingerprint"], recorded["fingerprint"]);
}

#[test]
fn a_recorded_check_is_repeated_with_the_newest_grading() {
    let fixture = Fixture::new();
    let stored = fixture.sampled(&[]);
    let id = stored.text("id");
    assert_contains(
        &refused(&fixture, &[id, "--like", id]),
        &["no grading", "--grader FILE"],
    );
    for code in ["exit 1", "exit 2"] {
        fixture.write("grader.json", &shell(code));
        graded(&fixture, &[id, "--grader", "grader.json"]);
    }
    let answer = graded(&fixture, &[id, "--like", id]);
    assert_eq!(answer["grading"]["result"]["exitCode"], 2);
    assert_eq!(answer["differences"], json!([]));
}

#[test]
fn two_gradings_at_the_same_time_both_survive() {
    let fixture = Fixture::new();
    let folder = fixture.path("record");
    let folder = folder.display();
    // Each command ends only after the other one has started.
    let grader = |own: &str, other: &str| {
        shell(&format!(
            "touch '{folder}/{own}'; until test -e '{folder}/{other}'; do sleep 0.02; done"
        ))
    };
    let stored = fixture.sampled(&[]);
    fixture.write("one.json", &grader("one", "two"));
    fixture.write("two.json", &grader("two", "one"));
    let start = |file: &str, marker: &str| {
        let arguments = ["bench", "grade", stored.text("id"), "--grader", file];
        fixture.waiting(&arguments, marker)
    };
    let one = start("one.json", "one");
    let two = start("two.json", "two");

    let outputs = [one.finish(), two.finish()];

    let record = record(&stored);
    let gradings = record["gradings"].as_array().assert_value();
    assert_eq!(gradings.len(), 2, "{record}");
    for output in &outputs {
        assert!(output.status.success(), "{}", stderr(output));
        assert!(gradings.contains(&printed(output)["grading"]));
    }
}

#[test]
fn an_interrupt_stops_the_grader_and_is_recorded() {
    let fixture = Fixture::new();
    fixture.scenario("fix", json!({}));
    let stored = fixture.sampled(&[]);
    fixture.write("grader.json", &held(&fixture, "checking"));
    let arguments = [
        "bench",
        "grade",
        stored.text("id"),
        "--grader",
        "grader.json",
    ];
    let started = fixture.waiting(&arguments, "checking");

    started.interrupt();
    let output = started.finish();

    assert!(!output.status.success(), "{output:?}");
    let grading = &printed(&output)["grading"];
    let expected = json!({"status": "not_graded", "reason": "interrupted"});
    assert_eq!(grading["result"], expected);
    assert_eq!(record(&stored), with_gradings(&stored, &[grading]));
    assert_nothing_left(&fixture);
    fixture.assert_no_process_left();
}

#[test]
fn an_interrupt_before_the_grader_starts_stores_nothing() {
    let fixture = Fixture::new();
    fixture.scenario("fix", json!({"grader": shell("exit 0")}));
    let stored = fixture.sampled(&[]);
    // Git stops while the checkout of the grader is made.
    let marker = fixture.path("record/applying");
    let git = format!(
        "#!/bin/sh\ncase \" $* \" in *' apply '*) touch '{}'; exec sleep 600;; esac\n\
         PATH=\"${{PATH#*:}}\" exec git \"$@\"\n",
        marker.display()
    );
    write_executable(&fixture.path("bin/git"), git.as_bytes(), 0o755).assert_value();
    let started = fixture.waiting(&["bench", "grade", stored.text("id")], "applying");

    started.interrupt();
    let output = started.finish();

    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_contains(&stderr(&output), &["nothing was stored"]);
    assert_eq!(record(&stored), stored.sample);
    assert_nothing_left(&fixture);
}

#[test]
fn a_sample_that_cannot_be_graded_here_is_refused() {
    let fixture = Fixture::new();
    let unknown = "01a2af6c-1dae-7c02-8e10-d83cbcd72ebc";
    assert_contains(
        &refused(&fixture, &[unknown]),
        &[unknown, "does not exist", "benchmarks"],
    );

    fixture.scenario("fix", json!({"grader": shell("exit 0")}));
    let stored = fixture.sampled(&[]);
    let id = stored.text("id");
    let other = fixture.path("other");
    let folder = other.to_str().assert_value();
    fixture.git(&["init", "--quiet", folder]);
    let output = fixture
        .command(&["bench", "grade", id])
        .current_dir(&other)
        .output()
        .assert_value();
    assert!(!output.status.success(), "{output:?}");
    assert_contains(&stderr(&output), &[&fixture.start, "git fetch"]);

    let file = stored.folder.join("sample.json");
    fs::write(&file, "{").assert_value();
    assert_contains(&refused(&fixture, &[id]), &["sample.json"]);
    fs::remove_file(&file).assert_value();
    assert_contains(&refused(&fixture, &[id]), &["incomplete", "interrupted"]);
}

#[test]
fn a_damaged_patch_is_refused_while_the_result_commit_exists() {
    let mut fixture = Fixture::new();
    fixture.start = fixture.commit("lines", "lines.txt", "1\n2\n3\n4\n");
    let look = "test \"$(sed -n 3p lines.txt)\" = new; test -e other.txt";
    fixture.scenario("fix", json!({"grader": shell(look)}));
    fixture.agent("printf '1\\n2\\nnew\\n3\\n4\\n' > lines.txt; echo x > other.txt");
    let stored = fixture.sampled(&[]);
    let id = stored.text("id");
    let head = stored.text("headCommit");
    let patch = fs::read_to_string(stored.patch()).assert_value();

    // Git applies all of these without an error.
    let mut misplaced = fixture.git(&["diff", "--unified=0", &fixture.start, head]);
    misplaced.push('\n');
    let second = patch.rfind("diff --git").assert_value();
    for damaged in [misplaced.as_str(), &patch[..second], ""] {
        fs::write(stored.patch(), damaged).assert_value();
        let problem = refused(&fixture, &[id]);
        let file = stored.patch();
        let file = file.to_str().assert_value();
        assert_contains(&problem, &[file, head, "run the scenario again"]);
        assert_eq!(record(&stored), stored.sample);
    }

    // Without the commit, the patch is all there is.
    fs::write(stored.patch(), patch).assert_value();
    fixture.git(&["branch", "--quiet", "-D", stored.text("branch")]);
    fixture.git(&["reflog", "expire", "--expire=now", "--all"]);
    fixture.git(&["gc", "--quiet", "--prune=now"]);
    let gone = try_git(&fixture.repository, &["cat-file", "-e", head]);
    assert!(!gone.status.success(), "{gone:?}");
    let answer = graded(&fixture, &[id]);
    assert_eq!(answer["grading"]["result"]["status"], "passed");
}

#[test]
fn a_check_that_asks_on_the_terminal_fails_at_once() {
    use std::fs::File;
    use std::os::fd::{AsRawFd as _, FromRawFd as _};
    use std::os::unix::process::CommandExt as _;

    let fixture = Fixture::new();
    let stored = fixture.sampled(&[]);
    fixture.write("grader.json", &shell("read answer </dev/tty"));
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: the two descriptors are writable, and the other arguments are optional.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0);
    // SAFETY: both descriptors were just opened and have no other owner.
    let (terminal, input) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    // SAFETY: only sets a flag of a descriptor that this test owns.
    let private = unsafe { libc::fcntl(terminal.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    assert_eq!(private, 0);
    let mut command = fixture.command(&[
        "bench",
        "grade",
        stored.text("id"),
        "--grader",
        "grader.json",
    ]);
    command
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: setsid and ioctl are async-signal-safe. They make the terminal that of the command.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().assert_value();
    let deadline = Instant::now() + DEADLINE;
    while child.try_wait().assert_value().is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("the check waits for an answer on the terminal");
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let output = child.wait_with_output().assert_value();

    assert!(output.status.success(), "{}", stderr(&output));
    let result = &printed(&output)["grading"]["result"];
    assert_eq!(result["status"], "failed", "{}", stderr(&output));
    assert!(result["exitCode"].is_i64(), "{result}");
}
