//! What leaves the machine on request, seen from a bare repository as the remote.
use std::fs;
use std::path::PathBuf;

use openengine_cluster_testkit::assertions::AssertValue;
use openengine_cluster_testkit::fixture::write_executable;
use serde_json::{Value, json};

use super::fixture::{Fixture, Stored};
use super::untouched;

const URL: &str = "https://git.example.invalid/acme/widgets.git";

/// A fixture whose `origin` is a bare repository with the branch `trunk`.
pub(super) struct Published {
    pub(super) fixture: Fixture,
    pub(super) remote: PathBuf,
}

impl Published {
    fn new() -> Self {
        Self::at(URL)
    }

    /// The remote needs a network URL. `git remote get-url` applies one rewriting rule and gives
    /// `url`; Git itself applies the second one when it connects, and reaches the folder.
    pub(super) fn at(url: &str) -> Self {
        let fixture = Fixture::new();
        let remote = fixture.path("remote.git");
        let folder = remote.to_str().assert_value();
        fixture.git(&["init", "--quiet", "--bare", folder]);
        fixture.git(&["push", "--quiet", folder, "trunk"]);
        fixture.git(&["remote", "add", "origin", "widgets:"]);
        fixture.git(&["config", &format!("url.{url}.insteadOf"), "widgets:"]);
        fixture.git(&["config", &format!("url.{folder}.insteadOf"), url]);
        assert_eq!(fixture.git(&["remote", "get-url", "origin"]), url);
        Self { fixture, remote }
    }

    fn remote_git(&self, arguments: &[&str]) -> String {
        super::git(&self.remote, arguments)
    }

    /// All refs of the remote except the branch it started with.
    pub(super) fn received(&self) -> Vec<String> {
        self.remote_git(&["for-each-ref", "--format=%(refname) %(objectname)"])
            .lines()
            .filter(|line| !line.starts_with("refs/heads/trunk "))
            .map(str::to_owned)
            .collect()
    }

    fn assert_received_only(&self, stored: &Stored) {
        let (branch, head) = (stored.text("branch"), stored.text("headCommit"));
        assert_eq!(self.received(), [format!("refs/heads/{branch} {head}")]);
        assert_eq!(stored.sample["delivery"]["remoteBranch"], branch);
        assert_eq!(stored.sample["delivery"]["pullRequest"], Value::Null);
    }

    /// The remote runs these shell commands before it accepts a push.
    fn before_receiving(&self, commands: &str) {
        let hook = format!("#!/bin/sh\n{commands}\n");
        let path = self.remote.join("hooks/pre-receive");
        fs::create_dir_all(self.remote.join("hooks")).assert_value();
        write_executable(&path, hook.as_bytes(), 0o755).assert_value();
    }
}

fn assert_undelivered(stored: &Stored) {
    let delivery = &stored.sample["delivery"];
    assert_eq!(delivery["remoteBranch"], Value::Null);
    assert_eq!(delivery["pullRequest"], Value::Null);
}

#[test]
fn a_push_sends_the_result_branch_and_nothing_else() {
    let published = Published::new();
    let fixture = &published.fixture;
    // Git would add this tag, which points into the pushed history.
    fixture.git(&["tag", "--annotate", "--message=start", "at-start", "HEAD~2"]);
    fixture.git(&["config", "push.followTags", "true"]);
    fixture.git(&["config", "push.recurseSubmodules", "on-demand"]);
    let before = untouched(fixture);

    let stored = fixture.sampled(&["--push"]);

    published.assert_received_only(&stored);
    let mut after = untouched(fixture);
    // The remote is the one thing that may change, and it was compared above.
    let remote_refs = after.pop().assert_value().0;
    assert!(remote_refs.contains("remote.git"), "{remote_refs}");
    assert_eq!(after, before[..before.len() - 1]);
    assert_eq!(stored.sample["conditions"], json!({"delivery": "pushed"}));
    let wall_time = stored.sample["wallTimeMs"].as_u64().assert_value();
    let delivery = stored.sample["delivery"]["timeMs"].as_u64().assert_value();
    assert!(0 < delivery && delivery < wall_time, "{}", stored.sample);
    let time = |field: &str| stored.sample["time"][field].as_u64().assert_value();
    let run_time = time("totalMs") + time("outsideNodesMs");
    assert_eq!(run_time + delivery, wall_time, "{}", stored.sample);
    assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new());
}

#[test]
fn a_failed_run_is_pushed_and_a_warm_up_is_not() {
    let published = Published::new();
    let fixture = &published.fixture;
    fixture.agent("echo partial > added.txt; exit 1");

    let stored = fixture.sampled(&["--push", "--warmup"]);

    stored.assert_failed("worker_failed");
    published.assert_received_only(&stored);
    let added = format!("{}:added.txt", stored.text("branch"));
    assert_eq!(published.remote_git(&["show", &added]), "partial");
}

#[test]
fn a_detached_head_does_not_prevent_a_push() {
    let published = Published::new();
    published
        .fixture
        .git(&["checkout", "--quiet", "--detach", "HEAD~1"]);

    let stored = published.fixture.sampled(&["--push"]);

    published.assert_received_only(&stored);
}

#[test]
fn a_remote_that_cannot_be_used_is_refused_before_the_warm_up() {
    let fixture = Fixture::new();
    // The repository of the scenario file is no replacement for a remote.
    fixture.scenario("fix", json!({"repository": URL}));
    for option in ["--push", "--allow-pr"] {
        let problem = fixture.refused(&["fix", "--warmup", option]);
        assert!(problem.contains("--set-upstream-to"), "{problem}");
    }
    fixture.git(&["remote", "add", "origin", "../elsewhere"]);
    let problem = fixture.refused(&["fix", "--push"]);
    assert!(problem.contains("HTTPS or SSH URL"), "{problem}");

    let published = Published::new();
    fs::rename(&published.remote, published.fixture.path("moved.git")).assert_value();
    let problem = published.fixture.refused(&["fix", "--push"]);
    assert!(problem.contains("could not read branch"), "{problem}");
}

#[test]
fn an_unusable_upstream_is_refused_and_never_replaced_by_another_remote() {
    let published = Published::new();
    let fixture = &published.fixture;
    let with_login = "https://user:secret-token@private.example.invalid/acme/widgets.git";
    fixture.git(&["remote", "add", "private", with_login]);
    // Without `branch.trunk.merge` the upstream is incomplete, but it names its remote.
    fixture.git(&["config", "branch.trunk.remote", "private"]);
    let refused = |expected: &str| {
        for option in ["--push", "--allow-pr"] {
            let problem = fixture.refused(&["fix", "--warmup", option]);
            assert!(problem.contains(expected), "{expected}: {problem}");
            assert!(!problem.contains("secret-token"), "{problem}");
            assert_eq!(published.received(), Vec::<String>::new());
        }
    };
    refused("use private, the upstream remote");
    fixture.git(&["config", "branch.trunk.merge", "refs/heads/trunk"]);
    refused("use private, the upstream remote");
    fixture.git(&["remote", "set-url", "private", "/srv/git/widgets.git"]);
    refused("use private, the upstream remote");
    // Git also accepts a URL in place of a remote's name.
    for unknown in [with_login, "missing", ""] {
        fixture.git(&["config", "branch.trunk.remote", unknown]);
        refused("names none of the remotes");
    }
}

#[test]
fn the_upstream_decides_between_several_usable_remotes() {
    let published = Published::new();
    let fixture = &published.fixture;
    let other = "https://other.example.invalid/acme/widgets.git";
    fixture.git(&["remote", "add", "other", other]);
    let problem = fixture.refused(&["fix", "--push"]);
    assert!(problem.contains("found no remote to use"), "{problem}");
    fixture.git(&["config", "branch.trunk.remote", "origin"]);

    let stored = fixture.sampled(&["--push"]);

    published.assert_received_only(&stored);
    let progress = format!("delivering {} to {URL}", stored.text("branch"));
    assert!(stored.errors.contains(&progress), "{}", stored.errors);
}

#[test]
fn a_remote_branch_in_the_way_is_refused_before_the_warm_up() {
    let published = Published::new();
    for branch in ["zeroshot-bench", "zeroshot-bench/fix"] {
        published.remote_git(&["branch", branch, "trunk"]);
        let before = published.received();
        let problem = published.fixture.refused(&["fix", "--warmup", "--push"]);
        assert!(problem.contains(&format!("branch {branch} on {URL}")));
        assert_eq!(published.received(), before);
        published.remote_git(&["branch", "--quiet", "-D", branch]);
    }
}

#[test]
fn a_host_without_a_forge_adapter_takes_a_push_but_no_pull_request() {
    let published = Published::new();
    let problem = published.fixture.refused(&["fix", "--allow-pr"]);
    for part in ["git.example.invalid", "`--push` works with any Git host"] {
        assert!(problem.contains(part), "{part}: {problem}");
    }
    assert_eq!(published.received(), Vec::<String>::new());
}

#[test]
fn a_rejected_push_keeps_the_sample_and_the_local_branch() {
    let published = Published::new();
    published.before_receiving("echo 'benchmarks are not welcome' >&2; exit 1");
    let fixture = &published.fixture;

    let stored = Stored::incomplete(&fixture.bench_run(&["fix", "--push"]));

    assert_undelivered(&stored);
    assert_eq!(published.received(), Vec::<String>::new());
    let branch = stored.text("branch");
    assert_eq!(
        fixture.git(&["rev-parse", branch]),
        stored.text("headCommit")
    );
    for part in [
        "benchmarks are not welcome",
        stored.text("id"),
        &format!("git push {URL} {branch}"),
    ] {
        assert!(stored.errors.contains(part), "{part}: {}", stored.errors);
    }
    assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new());
}

#[test]
fn an_interrupted_run_is_not_pushed() {
    let published = Published::new();
    let fixture = &published.fixture;
    fixture.agent("echo partial > added.txt; touch \"$RECORD/held\"; sleep 600");
    let started = fixture.started(&["--push"], "held");

    started.interrupt();
    let stored = Stored::printed(&started.finish());

    stored.assert_failed("force_stopped");
    assert_undelivered(&stored);
    assert_eq!(stored.sample["delivery"]["timeMs"], 0);
    assert_eq!(published.received(), Vec::<String>::new());
    let hint = "stays on the local branch";
    assert!(stored.errors.contains(hint), "{}", stored.errors);
}

#[test]
fn an_interrupt_during_the_push_stops_it_and_keeps_the_sample() {
    let published = Published::new();
    let fixture = &published.fixture;
    let marker = fixture.path("record/pushing");
    let marker = marker.to_str().assert_value();
    published.before_receiving(&format!("touch '{marker}'; sleep 600"));
    let started = fixture.started(&["--push"], "pushing");

    started.interrupt();
    let stored = Stored::incomplete(&started.finish());

    assert_eq!(stored.sample["outcome"]["status"], "succeeded");
    assert_undelivered(&stored);
    assert_eq!(published.received(), Vec::<String>::new());
    let problem = "interrupted during the delivery";
    assert!(stored.errors.contains(problem), "{}", stored.errors);
    assert_eq!(fixture.result_branches(), [stored.text("branch")]);
    assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new());
}
