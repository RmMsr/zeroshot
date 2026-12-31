//! What leaves the machine on request, seen from a bare repository as the remote.
use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use openengine_cluster_testkit::assertions::AssertValue;
use openengine_cluster_testkit::fixture::write_executable;
use serde_json::{Value, json};

use super::fixture::{Fixture, Stored, only_events};
use super::untouched;

const URL: &str = "https://git.example.invalid/acme/widgets.git";
const FORK_URL: &str = "https://git.example.invalid/somebody/widgets.git";
const WITH_LOGIN: &str = "https://user:secret-token@private.example.invalid/acme/widgets.git";

/// A bare repository in `folder` that Git reaches at `url`, a network URL as a delivery needs it.
/// `alias` stands for it in a remote's settings: `git remote get-url` applies one rewriting rule and
/// gives `url`; Git itself applies the second one when it connects, and reaches the folder.
fn host(fixture: &Fixture, (alias, url): (&str, &str), folder: &str) -> PathBuf {
    let remote = fixture.path(folder);
    let folder = remote.to_str().assert_value();
    fixture.git(&["init", "--quiet", "--bare", folder]);
    fixture.git(&["config", &format!("url.{url}.insteadOf"), alias]);
    fixture.git(&["config", &format!("url.{folder}.insteadOf"), url]);
    remote
}

/// All refs of a remote except the branch it may have started with.
fn received(remote: &Path) -> Vec<String> {
    super::git(
        remote,
        &["for-each-ref", "--format=%(refname) %(objectname)"],
    )
    .lines()
    .filter(|line| !line.starts_with("refs/heads/trunk "))
    .map(str::to_owned)
    .collect()
}

/// A fixture whose `origin` is a bare repository with the branch `trunk`.
pub(super) struct Published {
    pub(super) fixture: Fixture,
    pub(super) remote: PathBuf,
}

impl Published {
    pub(super) fn new() -> Self {
        Self::at(URL)
    }

    pub(super) fn at(url: &str) -> Self {
        let fixture = Fixture::new();
        let remote = host(&fixture, ("widgets:", url), "remote.git");
        fixture.git(&["push", "--quiet", remote.to_str().assert_value(), "trunk"]);
        fixture.git(&["remote", "add", "origin", "widgets:"]);
        assert_eq!(fixture.git(&["remote", "get-url", "origin"]), url);
        Self { fixture, remote }
    }

    pub(super) fn remote_git(&self, arguments: &[&str]) -> String {
        super::git(&self.remote, arguments)
    }

    pub(super) fn received(&self) -> Vec<String> {
        received(&self.remote)
    }

    fn assert_received_only(&self, stored: &Stored) {
        assert_received_only(&self.remote, stored);
    }

    /// The command refuses to deliver before the warm-up, and `origin` receives nothing.
    fn assert_refused(&self, expected: &str) {
        for option in ["--push", "--allow-pr"] {
            let problem = self.fixture.refused(&["fix", "--warmup", option]);
            assert!(problem.contains(expected), "{expected}: {problem}");
            assert!(!problem.contains("secret-token"), "{problem}");
            assert_eq!(self.received(), Vec::<String>::new());
        }
    }

    /// The remote runs these shell commands before it accepts a push.
    pub(super) fn before_receiving(&self, commands: &str) {
        let hook = format!("#!/bin/sh\n{commands}\n");
        let path = self.remote.join("hooks/pre-receive");
        fs::create_dir_all(self.remote.join("hooks")).assert_value();
        write_executable(&path, hook.as_bytes(), 0o755).assert_value();
    }
}

/// The result branch and nothing else, such as a trace of the check for write access.
fn assert_received_only(remote: &Path, stored: &Stored) {
    let (branch, head) = (stored.text("branch"), stored.text("headCommit"));
    assert_eq!(received(remote), [format!("refs/heads/{branch} {head}")]);
    assert_eq!(stored.sample["delivery"]["remoteBranch"], branch);
    assert_eq!(stored.sample["delivery"]["pullRequest"], Value::Null);
}

/// The delivery was reported when it started, and to which remote.
fn assert_told(stored: &Stored, remote: &str) {
    let delivery = json!({
        "event": "stage_started",
        "stage": "delivery",
        "sampleId": stored.text("id"),
        "branch": stored.text("branch"),
        "remote": remote,
    });
    let measured = json!({"event": "stage_started", "stage": "measured"});
    assert_eq!(stored.stages(), [&measured, &delivery]);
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
    assert_eq!(stored.sample["conditions"]["delivery"], "pushed");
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
        assert!(problem.contains("git remote add"), "{problem}");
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
fn a_remote_that_takes_no_push_is_refused_before_the_warm_up() {
    let published = Published::new();
    // Reading does not look at this setting, and receiving fails on its value.
    published.remote_git(&["config", "receive.fsckObjects", "notabool"]);

    let problem = published.fixture.refused(&["fix", "--warmup", "--push"]);

    for part in [
        &format!("{URL} can be read but not pushed to"),
        "Git login",
        "notabool",
    ] {
        assert!(problem.contains(part), "{part}: {problem}");
    }
    assert_eq!(published.received(), Vec::<String>::new());
}

#[test]
fn a_selected_remote_that_is_unusable_is_never_replaced_by_another_one() {
    let published = Published::new();
    let fixture = &published.fixture;
    fixture.git(&["remote", "add", "private", WITH_LOGIN]);
    // Without `branch.trunk.merge` the upstream is incomplete, but it names its remote.
    for setting in [
        "branch.trunk.remote",
        "remote.pushDefault",
        "branch.trunk.pushRemote",
    ] {
        fixture.git(&["remote", "set-url", "private", WITH_LOGIN]);
        fixture.git(&["config", setting, "private"]);
        let selected = format!("remote private, which the Git setting {setting} selects");
        published.assert_refused(&selected);
        fixture.git(&["remote", "set-url", "private", "/srv/git/widgets.git"]);
        published.assert_refused(&selected);
        // Git also accepts a URL in place of a remote's name.
        for unknown in [WITH_LOGIN, "missing", ""] {
            fixture.git(&["config", setting, unknown]);
            published.assert_refused(&format!("{setting} names none of the remotes"));
        }
    }
}

#[test]
fn a_blocked_or_ambiguous_push_url_is_never_replaced_by_the_fetch_url() {
    let published = Published::new();
    let fixture = &published.fixture;
    for blocked in ["no_push", "/srv/git/widgets.git", WITH_LOGIN] {
        fixture.git(&["remote", "set-url", "--push", "origin", blocked]);
        published.assert_refused("git remote set-url --push origin");
    }
    fixture.git(&["remote", "set-url", "--push", "origin", URL]);
    fixture.git(&["remote", "set-url", "--push", "--add", "origin", FORK_URL]);
    published.assert_refused("needs exactly one push URL");
}

/// Applies Git `settings` to a branch whose upstream is on `origin`, and pushes.
fn assert_pushed_to_the_fork(settings: &[(&str, &str)]) {
    let published = Published::new();
    let fixture = &published.fixture;
    let fork = host(fixture, ("fork:", FORK_URL), "fork.git");
    fixture.git(&["remote", "add", "fork", "fork:"]);
    fixture.git(&["config", "branch.trunk.remote", "origin"]);
    for (setting, value) in settings {
        fixture.git(&["config", setting, value]);
    }

    let stored = fixture.sampled(&["--push"]);

    assert_received_only(&fork, &stored);
    assert_eq!(published.received(), Vec::<String>::new(), "{settings:?}");
    assert_told(&stored, FORK_URL);
}

#[test]
fn a_push_url_receives_the_result() {
    assert_pushed_to_the_fork(&[("remote.origin.pushurl", "fork:")]);
}

#[test]
fn a_rewritten_push_url_receives_the_result() {
    assert_pushed_to_the_fork(&[(&format!("url.{FORK_URL}.pushInsteadOf"), "widgets:")]);
}

#[test]
fn the_default_push_remote_receives_the_result() {
    assert_pushed_to_the_fork(&[("remote.pushDefault", "fork")]);
}

#[test]
fn the_push_remote_of_the_branch_wins_over_the_default() {
    assert_pushed_to_the_fork(&[
        ("remote.pushDefault", "origin"),
        ("branch.trunk.pushRemote", "fork"),
    ]);
}

#[test]
fn several_remotes_are_refused_when_no_setting_selects_one() {
    let published = Published::new();
    let fixture = &published.fixture;
    fixture.git(&["remote", "add", "private", WITH_LOGIN]);
    for unusable in [WITH_LOGIN, "/srv/git/widgets.git"] {
        fixture.git(&["remote", "set-url", "private", unusable]);
        published.assert_refused("git branch --set-upstream-to");
        // The branch tracks another local branch.
        fixture.git(&["config", "branch.trunk.remote", "."]);
        published.assert_refused("git branch --set-upstream-to");
        fixture.git(&["config", "--unset", "branch.trunk.remote"]);
        fixture.git(&["checkout", "--quiet", "--detach"]);
        published.assert_refused("HEAD is detached, and there are several remotes");
        let problem = fixture.refused(&["fix", "--push"]);
        assert!(!problem.contains("--set-upstream-to"), "{problem}");
        fixture.git(&["checkout", "--quiet", "trunk"]);
    }
}

#[test]
fn a_branch_that_tracks_a_local_branch_uses_the_only_remote() {
    let published = Published::new();
    let fixture = &published.fixture;
    fixture.git(&["config", "branch.trunk.remote", "."]);

    let stored = fixture.sampled(&["--push"]);

    published.assert_received_only(&stored);
}

#[test]
fn a_branch_whose_settings_cannot_be_read_is_not_treated_as_one_without() {
    let published = Published::new();
    let refs = published.fixture.repository.join(".git");
    // Latin-1, for which Git reads `branch.*.remote` but the command cannot.
    let name = b"caf\xe9";
    let branch = refs
        .join("refs/heads")
        .join(std::ffi::OsStr::from_bytes(name));
    fs::write(branch, format!("{}\n", published.fixture.later)).assert_value();
    fs::write(
        refs.join("HEAD"),
        [b"ref: refs/heads/", &name[..], b"\n"].concat(),
    )
    .assert_value();

    published.assert_refused("UTF-8 name");
}

#[test]
fn the_upstream_decides_between_several_usable_remotes() {
    let published = Published::new();
    let fixture = &published.fixture;
    let other = "https://other.example.invalid/acme/widgets.git";
    fixture.git(&["remote", "add", "other", other]);
    let problem = fixture.refused(&["fix", "--push"]);
    assert!(problem.contains("there are several"), "{problem}");
    fixture.git(&["config", "branch.trunk.remote", "origin"]);

    let stored = fixture.sampled(&["--push"]);

    published.assert_received_only(&stored);
    assert_told(&stored, URL);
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
    assert_eq!(stored.stages().len(), 1, "{:?}", stored.events);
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

#[test]
fn a_command_killed_during_the_push_leaves_the_measured_sample() {
    for ending in [libc::SIGTERM, libc::SIGKILL] {
        let published = Published::new();
        let fixture = &published.fixture;
        let record = fixture.path("record");
        let record = record.to_str().assert_value();
        // The hook, `git receive-pack` and what started it all outlive the command.
        published.before_receiving(&format!(
            "cd '{record}'
cut -d ' ' -f 4 /proc/$PPID/stat > child-push
echo $PPID > child-receive
echo $$ > child-hook
touch pushing
waited=0
until [ -e released ] || [ $waited = 100 ]; do sleep 0.1; waited=$((waited + 1)); done"
        ));
        let started = fixture.started(&["--push"], "pushing");

        started.signal(ending);
        let output = started.finish();

        assert!(!output.status.success(), "{output:?}");
        let events = only_events(&output);
        let last = events.last().assert_value();
        let [folder] = fixture.stored().try_into().assert_value();
        let sample = fs::read(folder.join("sample.json")).assert_value();
        let sample: Value = serde_json::from_slice(&sample).assert_value();
        assert_eq!(sample["outcome"]["status"], "succeeded", "{sample}");
        let undelivered = json!({"remoteBranch": null, "pullRequest": null, "timeMs": 0});
        assert_eq!(sample["delivery"], undelivered);
        // Whoever finds these lines can find the sample.
        assert_eq!(last["stage"], "delivery", "{last}");
        assert_eq!(last["sampleId"], sample["id"], "{last}");
        let branch = sample["branch"].as_str().assert_value();
        assert_eq!(fixture.git(&["rev-parse", branch]), sample["headCommit"]);
        assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new());
        fs::write(fixture.path("record/released"), "").assert_value();
        fixture.assert_no_process_left();
    }
}

#[test]
fn a_delivery_that_cannot_be_stored_is_told_instead() {
    let published = Published::new();
    let fixture = &published.fixture;
    let samples = fixture.path("state/benchmarks/fix");
    let locked = samples.to_str().assert_value();
    published.before_receiving(&format!("chmod 500 '{locked}'/*"));

    let output = fixture.bench_run(&["fix", "--push"]);

    let [folder] = fixture.stored().try_into().assert_value();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).assert_value();
    // The last line holds the record as it is stored.
    let stored = Stored::incomplete(&output);
    let errors = &stored.errors;
    let [branch] = fixture.result_branches().try_into().assert_value();
    for part in [
        "lacks its delivery",
        &format!("local branch {branch}"),
        &format!("confirmed as pushed: {branch}"),
    ] {
        assert!(errors.contains(part), "{part}: {errors}");
    }
    assert!(!errors.contains("checkout"), "{errors}");
    assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new());
    assert_undelivered(&stored);
}
