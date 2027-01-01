//! What the agent can see of the repository that it works for.
use std::fs;

use openengine_cluster_testkit::assertions::AssertValue;

use super::fixture::{Fixture, LATER_WORK, git};

const LOOK_AROUND: &str = r#"
git cat-file --batch-all-objects --batch-check > "$RECORD/objects"
git cat-file --batch-all-objects --batch > "$RECORD/contents"
git for-each-ref > "$RECORD/refs"
git remote > "$RECORD/remotes"
cat .git/config > "$RECORD/config"
git reflog --all > "$RECORD/reflog"
git log --format=%H > "$RECORD/history"
git fsck --no-dangling
env > "$RECORD/environment"
if test -e .git/objects/info/alternates; then exit 1; fi
if git cat-file -e "$(cat "$RECORD/reference")"; then exit 1; fi
if git cat-file -e "$(cat "$RECORD/later")"; then exit 1; fi
echo done > added.txt
"#;

fn assert_isolated(fixture: &Fixture, history: &[&str]) {
    for (name, commit) in [("reference", &fixture.reference), ("later", &fixture.later)] {
        fs::write(fixture.path("record").join(name), commit).assert_value();
    }
    fixture.agent(LOOK_AROUND);

    let stored = fixture.sampled(&[]);

    let outcome = &stored.sample["outcome"]["status"];
    assert_eq!(outcome, "succeeded", "{}", stored.errors);
    assert_eq!(
        fixture.recorded("history").lines().collect::<Vec<_>>(),
        history
    );
    let contents = fs::read(fixture.path("record/contents")).assert_value();
    assert!(!String::from_utf8_lossy(&contents).contains(LATER_WORK));
    let source = fixture.repository.to_str().assert_value();
    for name in ["refs", "remotes", "config", "reflog", "objects"] {
        let text = fixture.recorded(name);
        for hidden in [
            &fixture.reference,
            &fixture.later,
            source,
            "trunk",
            "refs/tags",
        ] {
            assert!(!text.contains(hidden), "{name} shows {hidden}: {text}");
        }
    }
    assert_eq!(fixture.recorded("refs").lines().count(), 1);
    assert_eq!(fixture.recorded("remotes"), "");
    let workspace = fixture.recorded("workspace-1");
    assert!(!workspace.contains(source), "{workspace}");
    assert!(!fixture.recorded("environment").contains("GIT_DIR="));
}

#[test]
fn the_run_cannot_read_later_commits() {
    let fixture = Fixture::new();
    let root = fixture.git(&["rev-parse", &format!("{}^", fixture.start)]);
    assert_isolated(&fixture, &[&fixture.start, &root]);
}

#[test]
fn a_shallow_source_repository_gives_the_same_isolation() {
    let fixture = Fixture::shallow();
    let boundary = fs::read(fixture.repository.join(".git/shallow")).assert_value();
    assert_eq!(
        fixture.git(&["rev-parse", "--is-shallow-repository"]),
        "true"
    );

    assert_isolated(&fixture, &[&fixture.start]);

    let after = fs::read(fixture.repository.join(".git/shallow")).assert_value();
    assert_eq!(after, boundary);
}

#[test]
fn inherited_git_variables_do_not_lead_to_the_source_repository() {
    let fixture = Fixture::new();
    fixture.agent("env > \"$RECORD/environment\"; git rev-parse HEAD > \"$RECORD/head\"");

    let output = fixture
        .command(&["bench", "run", "fix"])
        .env("GIT_DIR", fixture.repository.join(".git"))
        .env("GIT_WORK_TREE", &fixture.repository)
        .output()
        .assert_value();

    let stored = super::Stored::printed(&output);
    assert_eq!(
        stored.sample["outcome"]["status"], "succeeded",
        "{}",
        stored.errors
    );
    assert_eq!(fixture.recorded("head").trim(), fixture.start);
    let environment = fixture.recorded("environment");
    assert!(!environment.contains("GIT_DIR="), "{environment}");
    assert_eq!(fixture.git(&["rev-parse", "HEAD"]), fixture.later);
}

#[test]
fn files_that_only_this_repository_ignores_stay_out_of_the_result() {
    let fixture = Fixture::new();
    let exclude = fixture.repository.join(".git/info");
    fs::create_dir_all(&exclude).assert_value();
    fs::write(exclude.join("exclude"), "*.log\n").assert_value();
    fixture.agent("echo noise > build.log; echo result > added.txt");

    let stored = fixture.sampled(&[]);

    let files = fixture.git(&["ls-tree", "--name-only", stored.text("branch")]);
    assert_eq!(files, "added.txt\nseed.txt");
}

#[test]
fn a_partial_clone_without_the_start_commit_says_how_to_fetch_it() {
    let fixture = Fixture::new();
    let complete = fixture.path("complete");
    let clone = fixture.path("clone");
    fs::rename(&fixture.repository, &complete).assert_value();
    git(&complete, &["config", "uploadpack.allowFilter", "true"]);
    let url = format!("file://{}", complete.display());
    let folder = clone.to_str().assert_value();
    git(
        &complete,
        &["clone", "--quiet", "--filter=blob:none", &url, folder],
    );
    fs::rename(clone, &fixture.repository).assert_value();
    for name in ["graph.json", "runtime.json"] {
        fs::copy(complete.join(name), fixture.repository.join(name)).assert_value();
    }
    fixture.scenario("fix", serde_json::json!({}));

    // The warm-up needs the same checkout, so it is no stage that started either.
    for options in [&["fix"][..], &["fix", "--warmup"]] {
        let problem = fixture.refused(options);

        assert!(
            problem.contains("git fetch --refetch --no-filter"),
            "{problem}"
        );
    }
}
