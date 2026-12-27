//! `zeroshot bench run` with the shipped binary, real temporary repositories and a fake Codex.
#![cfg(target_os = "linux")]
use std::fs;
use std::path::Path;

use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::{Value, json};

#[path = "native_v2_cli_bench_run/delivery.rs"]
mod delivery;
#[path = "native_v2_cli_bench_run/fixture.rs"]
mod fixture;
#[path = "native_v2_cli_bench_run/forgejo.rs"]
mod forgejo;
#[path = "native_v2_cli_bench_run/isolation.rs"]
mod isolation;
#[path = "native_v2_cli_bench_run/lfs.rs"]
mod lfs;
#[path = "native_v2_cli_bench_run/memory.rs"]
mod memory;
#[path = "native_v2_cli_bench_run/refusals.rs"]
mod refusals;
#[path = "native_v2_cli_bench_run/repositories.rs"]
mod repositories;
#[path = "native_v2_cli_bench_run/stopping.rs"]
mod stopping;

use fixture::{Fixture, Stored, agent_binding, git, runtime};

/// Everything in the user's repository that a benchmark must leave alone.
fn untouched(fixture: &Fixture) -> Vec<(String, Vec<u8>)> {
    let mut state = Vec::new();
    for file in ["index", "HEAD", "config", "logs/HEAD", "FETCH_HEAD"] {
        let contents = fs::read(fixture.repository.join(".git").join(file)).unwrap_or_default();
        state.push((file.to_owned(), contents));
    }
    for arguments in [
        &["--no-optional-locks", "status", "--porcelain"][..],
        &["stash", "list"],
        &["for-each-ref", "--exclude=refs/heads/zeroshot-bench"],
        &["--git-dir=../remote.git", "for-each-ref"],
    ] {
        state.push((arguments.join(" "), fixture.git(arguments).into_bytes()));
    }
    state
}

/// The patch of `stored` turns the start commit into the files of its branch.
fn assert_patch_gives_branch(fixture: &Fixture, stored: &Stored) {
    let copy = fixture.path(&format!("applied-{}", stored.text("id")));
    let folder = copy.to_str().assert_value();
    fixture.git(&[
        "worktree",
        "add",
        "--quiet",
        "--detach",
        folder,
        &fixture.start,
    ]);
    let patch = stored.patch();
    if fs::metadata(&patch).assert_value().len() > 0 {
        git(&copy, &["apply", "--index", patch.to_str().assert_value()]);
    }
    let applied = git(&copy, &["write-tree"]);
    let branch = format!("{}^{{tree}}", stored.text("branch"));
    assert_eq!(applied, fixture.git(&["rev-parse", &branch]));
}

fn files(fixture: &Fixture, commit: &str) -> Vec<String> {
    fixture
        .git(&["ls-tree", "-r", "--name-only", commit])
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_succeeded_run_leaves_a_sample_a_branch_and_nothing_else() {
    let fixture = Fixture::new();
    let remote = fixture.path("remote.git");
    let remote = remote.to_str().assert_value();
    fixture.git(&["init", "--quiet", "--bare", remote]);
    fixture.git(&["remote", "add", "origin", remote]);
    fixture.git(&["push", "--quiet", "--set-upstream", "origin", "trunk"]);
    fs::write(fixture.repository.join("seed.txt"), "uncommitted").assert_value();
    fs::write(fixture.repository.join("staged.txt"), "staged").assert_value();
    fixture.git(&["add", "staged.txt"]);
    fs::write(
        fixture.repository.join(".git/FETCH_HEAD"),
        "earlier fetch\n",
    )
    .assert_value();
    let before = untouched(&fixture);

    let stored = fixture.sampled(&[]);

    assert_eq!(untouched(&fixture), before);
    let id = stored.text("id");
    assert_eq!(stored.folder, fixture.path("state/benchmarks/fix").join(id));
    let branch = format!("zeroshot-bench/fix/{id}");
    let head = fixture.git(&["rev-parse", &branch]);
    assert_eq!(
        fixture.git(&["rev-parse", &format!("{head}^@")]),
        fixture.start
    );
    let digest = stored.sample["scenario"]["digest"].as_str().assert_value();
    assert_eq!(digest.len(), 64, "{digest}");
    let started = stored.sample["startedAt"].as_u64().assert_value();
    let wall_time = stored.sample["wallTimeMs"].as_u64().assert_value();
    assert!(wall_time > 0);
    assert_eq!(
        stored.sample,
        json!({
            "schema": "zeroshot.benchmark-sample/v1",
            "id": id,
            "scenario": {"name": "fix", "digest": digest, "startCommit": fixture.start},
            "startedAt": started,
            "role": "baseline",
            "tags": {},
            "conditions": {"delivery": "local"},
            "fingerprint": stored.text("fingerprint"),
            "outcome": {"status": "succeeded"},
            "wallTimeMs": wall_time,
            "tokenUsage": stored.sample["tokenUsage"],
            "retries": 0,
            "runId": stored.text("runId"),
            "branch": branch,
            "headCommit": head,
            "delivery": {"remoteBranch": null, "pullRequest": null, "timeMs": 0},
        })
    );
    assert_eq!(stored.text("fingerprint").len(), 64);
    assert_eq!(stored.sample["tokenUsage"]["inputTokens"], 100);
    assert_eq!(stored.sample["tokenUsage"]["outputTokens"], 7);
    assert_eq!(files(&fixture, &head), ["added.txt", "seed.txt"]);
    assert_eq!(fixture.git(&["show", &format!("{head}:seed.txt")]), "seed");
    let message = fixture.git(&["show", "--no-patch", "--format=%B", &head]);
    assert!(message.contains("fix") && message.contains(id), "{message}");
    assert_patch_gives_branch(&fixture, &stored);
    assert_eq!(fixture.checkouts(), Vec::<std::path::PathBuf>::new());
    let hint = format!("zeroshot watch {}", stored.text("runId"));
    assert!(stored.errors.contains(&hint), "{}", stored.errors);
    fixture.assert_no_process_left();
}

#[test]
fn samples_are_private() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new();
    let stored = fixture.sampled(&[]);
    let mode = |path: &Path| fs::metadata(path).assert_value().permissions().mode() & 0o077;
    assert_eq!(mode(&stored.folder), 0);
    assert_eq!(mode(&stored.folder.join("sample.json")), 0);
}

#[test]
fn a_failed_run_is_a_sample_with_its_partial_change() {
    let fixture = Fixture::new();
    fixture.agent("echo partial > added.txt; exit 1");

    let stored = fixture.sampled(&[]);

    stored.assert_failed("worker_failed");
    let branch = stored.text("branch");
    assert_eq!(
        fixture.git(&["show", &format!("{branch}:added.txt")]),
        "partial"
    );
    assert_patch_gives_branch(&fixture, &stored);
    assert_eq!(fixture.checkouts(), Vec::<std::path::PathBuf>::new());
}

#[test]
fn a_run_without_changes_has_an_empty_patch_and_no_commit() {
    let fixture = Fixture::new();
    fixture.agent("true");

    let stored = fixture.sampled(&[]);

    assert_eq!(stored.text("headCommit"), fixture.start);
    assert_eq!(
        fixture.git(&["rev-parse", stored.text("branch")]),
        fixture.start
    );
    assert_eq!(fs::read(stored.patch()).assert_value(), b"");
}

#[test]
fn whatever_the_agent_does_with_git_the_result_is_one_commit() {
    let fixture = Fixture::new();
    for (name, commands) in [
        (
            "commits",
            "echo one > one.txt; git add one.txt; git commit -qm one
             echo two > two.txt; git add two.txt; git commit -qm two
             echo three > three.txt",
        ),
        (
            "unfinished merge",
            "git checkout -qb other; echo other > seed.txt; git commit -qam other
             git checkout -q main; echo mine > seed.txt; git commit -qam mine
             if git merge other; then exit 1; fi
             test -f .git/MERGE_HEAD; echo resolved > seed.txt
             touch one.txt two.txt three.txt",
        ),
        (
            "orphan branch and a locked index",
            "git checkout -q --orphan unrelated; git commit -qm unrelated
             touch one.txt two.txt three.txt .git/index.lock",
        ),
        ("no index", "rm .git/index; touch one.txt two.txt three.txt"),
        (
            "other work tree",
            "touch one.txt two.txt three.txt; git config core.worktree \"$RECORD\"",
        ),
    ] {
        fixture.agent(&format!(
            "export GIT_AUTHOR_NAME=a GIT_AUTHOR_EMAIL=a@example.invalid
             export GIT_COMMITTER_NAME=a GIT_COMMITTER_EMAIL=a@example.invalid
             {commands}"
        ));

        let stored = fixture.sampled(&[]);

        assert_eq!(stored.sample["outcome"]["status"], "succeeded", "{name}");
        let head = stored.text("headCommit");
        let parents = fixture.git(&["rev-parse", &format!("{head}^@")]);
        assert_eq!(parents, fixture.start, "{name}");
        let expected = ["one.txt", "seed.txt", "three.txt", "two.txt"];
        assert_eq!(files(&fixture, head), expected, "{name}");
        assert_patch_gives_branch(&fixture, &stored);
    }
    assert_eq!(fixture.stored().len(), 5);
    assert_eq!(fixture.result_branches().len(), 5);
}

#[test]
fn binary_files_and_modes_survive_the_patch() {
    let fixture = Fixture::new();
    fixture
        .agent("printf 'a\\000b\\r\\n' > data.bin; echo x > run.sh; chmod +x run.sh; rm seed.txt");

    let stored = fixture.sampled(&[]);

    assert_eq!(
        files(&fixture, stored.text("branch")),
        ["data.bin", "run.sh"]
    );
    assert_patch_gives_branch(&fixture, &stored);
}

/// The run succeeded but its result was not collected. Answers with the kept checkout.
fn assert_uncollected(fixture: &Fixture, stored: &Stored) -> std::path::PathBuf {
    let errors = &stored.errors;
    let outcome = &stored.sample["outcome"]["status"];
    assert_eq!(outcome, "succeeded", "{errors}");
    assert_eq!(stored.sample["branch"], Value::Null);
    assert_eq!(stored.sample["headCommit"], Value::Null);
    assert!(!stored.patch().exists());
    assert_eq!(fixture.result_branches(), Vec::<String>::new());
    let mut checkouts = fixture.checkouts();
    checkouts.retain(|path| errors.contains(path.to_str().assert_value()));
    assert_eq!(checkouts.len(), 1, "{errors}");
    checkouts.remove(0)
}

#[test]
fn a_result_that_cannot_be_collected_keeps_the_checkout() {
    let fixture = Fixture::new();
    fixture.agent("rm -rf .git; echo kept > added.txt");

    let stored = Stored::incomplete(&fixture.bench_run(&["fix"]));

    let checkout = assert_uncollected(&fixture, &stored);
    assert!(checkout.join("added.txt").exists());
}

#[test]
fn options_describe_the_sample() {
    let fixture = Fixture::new();

    let stored = fixture.sampled(&[
        "--experiment",
        "terser prompt",
        "--tag",
        "model=a=b",
        "--tag",
        "empty=",
    ]);

    assert_eq!(stored.sample["role"], "experiment");
    assert_eq!(stored.sample["experiment"], "terser prompt");
    assert_eq!(stored.sample["tags"], json!({"empty": "", "model": "a=b"}));
}

#[test]
fn a_warm_up_runs_first_and_is_not_a_sample() {
    let fixture = Fixture::new();
    // Only the first workspace fails, also when the harness tries again there. That must not keep
    // the measured run from taking place.
    fixture.agent(
        "test -e \"$RECORD/first\" || pwd > \"$RECORD/first\"
         test \"$(cat \"$RECORD/first\")\" != \"$PWD\"
         echo measured > added.txt",
    );

    let stored = fixture.sampled(&["--warmup"]);

    assert_eq!(stored.sample["outcome"]["status"], "succeeded");
    let branch = stored.text("branch");
    assert_eq!(
        fixture.git(&["show", &format!("{branch}:added.txt")]),
        "measured"
    );
    assert_eq!(fixture.stored(), std::slice::from_ref(&stored.folder));
    assert_eq!(fixture.result_branches(), [branch]);
    assert_eq!(fixture.checkouts(), Vec::<std::path::PathBuf>::new());
    for text in ["warm-up run", "worker_failed", "measured run"] {
        assert!(stored.errors.contains(text), "{text}: {}", stored.errors);
    }
}

#[test]
fn repeated_loop_rounds_are_retries() {
    let fixture = Fixture::new();
    let mut graph = fixture.read("graph.json");
    let worker = graph["root"]["children"][0].clone();
    let done = json!({"kind": "in", "labels": ["yes"],
        "value": {"source": "signal", "name": "check", "field": "done"}});
    graph["root"]["children"] = json!([
        {"kind": "loop", "name": "review", "state": {"kind": "null"}, "maxIterations": 5,
         "promotedStatePaths": [], "until": done,
         "body": {"kind": "seq", "name": "round", "state": {"kind": "null"},
            "promotedStatePaths": [], "children": [worker,
            {"kind": "verifier", "name": "check", "worker": "agent.check@1",
             "instructions": "Check the round.", "input": {"kind": "null"},
             "output": {"kind": "null"}, "signals": {"done": ["yes", "no"]},
             "diagnostic": {"kind": "null"}, "inputBindings": [], "writeBindings": [],
             "attempts": 1}]}},
        {"kind": "choice", "name": "result", "state": {"kind": "null"},
         "promotedStatePaths": [],
         "branches": [{"when": done, "node": {"kind": "succeed", "name": "done",
            "output": {"kind": "null"}, "bindings": []}}],
         "otherwise": {"kind": "fail", "name": "failed", "reason": "check_failed"}}
    ]);
    fixture.write("graph.json", &graph);
    let mut plan = runtime();
    plan["nodes"]["check"] = agent_binding();
    fixture.write("runtime.json", &plan);

    let stored = fixture.sampled(&[]);

    assert_eq!(
        stored.sample["outcome"]["status"], "succeeded",
        "{}",
        stored.errors
    );
    assert_eq!(fixture.turns(), 6);
    assert_eq!(stored.sample["retries"], 2);
}
