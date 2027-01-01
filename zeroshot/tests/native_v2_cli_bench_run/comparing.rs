//! `bench history` and `bench compare` of stored samples.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{SystemTime, UNIX_EPOCH};

use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::{Value, json};

use super::fixture::{Fixture, Stored, entries};
use super::grading::shell;
use super::refusals::assert_contains;

const DAY: u64 = 24 * 60 * 60 * 1_000;

fn days_ago(days: u64) -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).assert_value();
    u64::try_from(now.as_millis()).assert_value() - days * DAY
}

/// Stores `record` as another sample that started at `started_at`, and answers with its ID.
fn copied(fixture: &Fixture, record: &Value, (number, started_at): (u32, u64)) -> String {
    let id = format!("01a2af6c-1dae-7c02-8e10-{number:012}");
    let mut record = record.clone();
    record["id"] = json!(id);
    record["startedAt"] = json!(started_at);
    let folder = samples(fixture).join(&id);
    fs::create_dir_all(&folder).assert_value();
    fs::write(folder.join("sample.json"), record.to_string()).assert_value();
    id
}

fn samples(fixture: &Fixture) -> PathBuf {
    fixture.path("state/benchmarks/fix")
}

/// Every file and folder, also those of Git, below `folder` with its content.
fn contents(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for path in entries(folder) {
        if path.is_dir() {
            found.push((path.clone(), Vec::new()));
            found.extend(contents(&path));
        } else {
            let content = fs::read(&path).unwrap_or_default();
            found.push((path, content));
        }
    }
    found.sort();
    found
}

/// Runs a command that must change neither the stored samples nor the repository and starts no agent.
fn read_only(fixture: &Fixture, arguments: &[&str]) -> Output {
    let state = |fixture: &Fixture| {
        let folders = ["state", "state-worktrees", "config", "home", "checkout"];
        let contents = folders.map(|folder| contents(&fixture.path(folder)));
        (contents, fixture.turns())
    };
    let before = state(fixture);
    let output = fixture.zeroshot(&[&["bench"], arguments].concat());
    assert!(before == state(fixture), "{arguments:?} changed something");
    output
}

fn text(output: &[u8]) -> String {
    String::from_utf8(output.to_vec()).assert_value()
}

fn shown(fixture: &Fixture, arguments: &[&str]) -> (String, String) {
    let output = read_only(fixture, arguments);
    assert!(output.status.success(), "{output:?}");
    (text(&output.stdout), text(&output.stderr))
}

/// For arguments that make the command print JSON.
fn document(fixture: &Fixture, arguments: &[&str]) -> Value {
    let (stdout, stderr) = shown(fixture, arguments);
    assert_eq!(stderr, "");
    serde_json::from_str(&stdout).assert_value()
}

/// The command refuses in every format with the same message on stderr and prints nothing.
fn refused(fixture: &Fixture, arguments: &[&str]) -> String {
    let refusal = |format: &[&str]| {
        let output = read_only(fixture, &[arguments, format].concat());
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        text(&output.stderr)
    };
    let problem = refusal(&[]);
    assert_eq!(refusal(&["--as-text"]), problem);
    problem
}

fn ids(samples: &Value) -> Vec<&str> {
    let samples = samples.as_array().assert_value();
    samples
        .iter()
        .map(|sample| sample["id"].as_str().assert_value())
        .collect()
}

/// Two measured samples under different conditions: a graded baseline sample and one of the
/// experiment `terse prompt`.
fn measured(fixture: &Fixture) -> [Stored; 2] {
    fixture.scenario("fix", json!({"grader": shell("test -e added.txt")}));
    let baseline = fixture.sampled(&["--tag", "build=1"]);
    fixture.codex_version("0.156.0");
    fixture.agent("true");
    let experiment = fixture.sampled(&["--experiment", "terse prompt"]);
    [baseline, experiment]
}

#[test]
fn measured_samples_are_listed_and_compared() {
    let fixture = Fixture::new();
    let [baseline, experiment] = measured(&fixture);
    let older = copied(&fixture, &baseline.sample, (1, days_ago(2)));
    let oldest = copied(&fixture, &baseline.sample, (2, days_ago(20)));
    let (newest, changed) = (baseline.text("id"), experiment.text("id"));
    let unreadable = samples(&fixture).join("from-the-future");
    fs::create_dir(&unreadable).assert_value();
    fs::write(unreadable.join("sample.json"), "{\"schema\": 2}").assert_value();
    fs::create_dir(samples(&fixture).join("interrupted")).assert_value();
    let skipped = unreadable.to_str().assert_value();

    let history = document(&fixture, &["history", "fix"]);
    assert_eq!(
        ids(&history["samples"]),
        [oldest.as_str(), &older, newest, changed]
    );
    let last = &history["samples"][3];
    assert_eq!(
        last["conditionsChange"],
        json!({"since": newest, "differences": [{
            "part": "nodes.worker.harnessVersion",
            "earlier": {"state": "known", "value": "0.155.0"},
            "later": {"state": "known", "value": "0.156.0"},
        }], "unconfirmed": []})
    );
    assert_eq!(last["fingerprint"], experiment.sample["fingerprint"]);
    assert_eq!(last["path"], json!(experiment.folder));
    assert_eq!(
        last["measurements"]["wallTimeMs"]["value"],
        experiment.sample["wallTimeMs"]
    );
    let failed = json!({"status": "failed", "exitCode": 1});
    assert_eq!(last["gradings"][0]["result"], failed);
    assert_eq!(history["unreadable"][0]["path"], skipped);
    let (plain, errors) = shown(&fixture, &["history", "fix", "--as-text"]);
    assert_contains(
        &plain,
        &[
            newest,
            "experiment \"terse prompt\"",
            "conditions changed since",
            "0.155.0 -> 0.156.0",
            "tags: build=1",
        ],
    );
    assert_contains(&errors, &["skipped", skipped]);
    filters_select_the_listed_samples(&fixture, ([&oldest, &older, newest], changed));

    let arguments = ["compare", "fix", "--experiment", "terse prompt"];
    let comparison = document(&fixture, &arguments);
    assert_eq!(ids(&comparison["samples"]["baseline"]), [&older, newest]);
    assert_eq!(ids(&comparison["samples"]["compared"]), [changed]);
    let wall_time = &comparison["measurements"][0];
    assert_eq!(wall_time["measurement"], "wallTimeMs");
    assert_eq!(
        wall_time["compared"]["median"],
        experiment.sample["wallTimeMs"]
    );
    let differing = comparison["conditions"]["differences"].as_array();
    let differing: Vec<_> = differing
        .assert_value()
        .iter()
        .map(|difference| difference["part"].as_str().assert_value())
        .collect();
    assert_eq!(differing, ["nodes.worker.harnessVersion", "tags.build"]);
    let passed = &comparison["gradings"]["groups"][0]["passed"];
    assert_eq!(passed["differencePercentagePoints"], -100, "{comparison}");
    assert_eq!(comparison["unreadable"][0]["path"], skipped);
    let (plain, errors) = shown(&fixture, &[&arguments[..], &["--as-text"]].concat());
    // Stdout is no terminal here, so nothing is cut to a width or coloured.
    assert!(!plain.contains('\u{1b}'), "{plain:?}");
    let title = format!("── fix {}", "─".repeat(117));
    assert_eq!(plain.lines().next(), Some(title.as_str()));
    let (card, notes) = plain.split_once("\n── Notes ").assert_value();
    assert_contains(
        card,
        &[
            "\n○ BASELINE  latest baseline, last 7 days · 2 samples, 2 succeeded\n",
            "\n● COMPARED  experiment \"terse prompt\" · 1 sample, 1 succeeded\n",
            "\nwallTimeMs\n  baseline  ",
            "\nnodes.worker.harnessVersion           0.155.0             0.156.0\n",
            "-100.0 percentage points",
        ],
    );
    assert_contains(notes, &["\nWarning: the baseline has only 2 samples"]);
    assert!(!card.contains("Warning:"), "{plain}");
    assert_contains(&errors, &["skipped", skipped]);

    // Without an experiment the newest baseline sample stands beside those before it.
    let drift = document(&fixture, &["compare", "fix", "--window", "30"]);
    let sides = &drift["samples"];
    assert_eq!(ids(&sides["baseline"]), [oldest.as_str(), &older]);
    assert_eq!(ids(&sides["compared"]), [newest]);
    let (plain, _) = shown(&fixture, &["compare", "fix", "--as-text"]);
    // Codex names no model, so whether the alias still means the same one is not known.
    assert_contains(
        &plain,
        &[
            "○ BASELINE  earlier baselines, last 7 days · 1 sample, 1 succeeded\n",
            "● COMPARED  newest baseline sample · 1 sample, 1 succeeded\n",
            "no known difference",
        ],
    );
    let (card, notes) = plain.split_once("\n── Notes ").assert_value();
    assert_contains(
        notes,
        &[
            "\nCannot be confirmed as equal, because ",
            "nodes.worker.resolvedModels",
        ],
    );
    assert!(!card.contains("nodes.worker.resolvedModels"), "{plain}");
}

/// What the command prints to a terminal of this width.
fn on_terminal(fixture: &Fixture, columns: u16, environment: &[(&str, &str)]) -> String {
    use std::fs::File;
    use std::io::Read as _;
    use std::os::fd::FromRawFd as _;

    let size = libc::winsize {
        ws_row: 24,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: the two descriptors are writable, `size` lives during the call, and the other arguments
    // are optional.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &size,
        )
    };
    assert_eq!(opened, 0);
    // SAFETY: both descriptors were just opened and have no other owner.
    let (mut terminal, output) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    let mut command = fixture.command(&["bench", "compare", "fix", "--as-text"]);
    command
        .env("TERM", "xterm")
        .envs(environment.iter().copied());
    let mut child = command.stdout(output).spawn().assert_value();
    // Only the child still holds the other end, so reading stops when it has ended.
    drop(command);
    let (mut shown, mut buffer) = (Vec::new(), [0; 4_096]);
    while let Ok(length @ 1..) = terminal.read(&mut buffer) {
        shown.extend_from_slice(&buffer[..length]);
    }
    assert!(child.wait().assert_value().success());
    text(&shown).replace("\r\n", "\n")
}

#[test]
fn a_terminal_gets_colour_and_a_card_of_its_width() {
    let fixture = Fixture::new();
    let stored = fixture.sampled(&[]);
    copied(&fixture, &stored.sample, (1, days_ago(2)));
    let (piped, _) = shown(&fixture, &["compare", "fix", "--as-text"]);
    let axis = |card: &str| {
        let line = card.lines().find(|line| line.contains("-30m"));
        line.assert_value().to_owned()
    };
    assert_contains(&axis(&piped), &["Majority range (full range)"]);

    let colour = [
        "\u{1b}[36m○ BASELINE\u{1b}[0m",
        "\u{1b}[35m● COMPARED\u{1b}[0m",
    ];
    assert_contains(&on_terminal(&fixture, 140, &[("NO_COLOR", "")]), &colour);
    for refused in [("NO_COLOR", "1"), ("TERM", "dumb")] {
        assert_eq!(on_terminal(&fixture, 140, &[refused]), piped);
        let narrow = on_terminal(&fixture, 80, &[refused]);
        assert!(!narrow.contains('\u{1b}'), "{narrow:?}");
        assert_eq!(
            narrow.lines().next().map(|line| line.chars().count()),
            Some(80)
        );
        assert!(!axis(&narrow).contains("Majority range"), "{narrow}");
    }
}

/// `tagged` are the samples with the tag `build=1`, `experiment` is the one of `terse prompt`. A
/// record that cannot be read is stored beside them.
fn filters_select_the_listed_samples(fixture: &Fixture, (tagged, experiment): ([&str; 3], &str)) {
    let by_experiment = ["--experiment", "terse prompt"];
    let by_tag = ["--tag", "build=1"];
    let both = [by_experiment, by_tag].concat();
    for (filter, expected) in [
        (&by_experiment[..], &[experiment][..]),
        (&by_tag, &tagged),
        (&both, &[]),
        (&["--experiment", "terse"], &[]),
        (&["--tag", "build=2"], &[]),
        (&["--tag", "build="], &[]),
    ] {
        let arguments = [&["history", "fix"], filter].concat();
        let history = document(fixture, &arguments);
        assert_eq!(ids(&history["samples"]), expected, "{filter:?}");
        // The change since the baseline has no listed sample to refer to.
        for sample in history["samples"].as_array().assert_value() {
            assert_eq!(sample["conditionsChange"], Value::Null, "{filter:?}");
        }
        let unreadable = history["unreadable"].as_array();
        assert_eq!(unreadable.map(Vec::len), Some(1), "{filter:?}");
        let (plain, errors) = shown(fixture, &[&arguments[..], &["--as-text"]].concat());
        for id in tagged.iter().chain([&experiment]) {
            assert_eq!(plain.contains(id), expected.contains(id), "{plain}");
        }
        assert_contains(&errors, &["skipped"]);
        if expected.is_empty() {
            assert_contains(&plain, &["0 samples", "`zeroshot bench history fix`"]);
        }
    }
}

#[test]
fn json_is_no_option_because_it_is_the_default() {
    let fixture = Fixture::new();
    for command in ["history", "compare"] {
        let output = read_only(&fixture, &[command, "fix", "--json"]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_contains(&text(&output.stderr), &["unexpected argument '--json'"]);
    }
}

#[test]
fn another_model_behind_an_alias_is_recorded_and_shown_as_a_difference() {
    let fixture = Fixture::new();
    fixture.claude(("runtime.json", "worker"), "claude-opus-5-6");
    let one = fixture.sampled(&[]);
    let same = fixture.sampled(&[]);
    fixture.claude_model("claude-opus-5-7");
    let other = fixture.sampled(&["--experiment", "later"]);

    let mut resolved = Vec::new();
    for stored in [&one, &same, &other] {
        assert_eq!(stored.sample["outcome"]["status"], "succeeded");
        let worker = &stored.sample["conditions"]["nodes"]["worker"];
        assert_eq!(worker["model"], "opus");
        resolved.push(worker["resolvedModels"].clone());
    }
    let [earlier, later] = [json!(["claude-opus-5-6"]), json!(["claude-opus-5-7"])];
    assert_eq!(resolved, [earlier.clone(), earlier.clone(), later.clone()]);
    assert_eq!(one.text("fingerprint"), same.text("fingerprint"));
    assert_ne!(one.text("fingerprint"), other.text("fingerprint"));
    // Nothing else in the conditions changed.
    let mut conditions = other.sample["conditions"].clone();
    conditions["nodes"]["worker"]["resolvedModels"] = earlier.clone();
    assert_eq!(conditions, one.sample["conditions"]);

    // The plan sets no effort, and the default of the harness can differ between models.
    let default = json!({"state": "harness_default"});
    let history = document(&fixture, &["history", "fix"]);
    assert_eq!(
        history["samples"][2]["conditionsChange"],
        json!({"since": same.text("id"), "differences": [{
            "part": "nodes.worker.resolvedModels",
            "earlier": {"state": "known", "value": earlier},
            "later": {"state": "known", "value": later},
        }], "unconfirmed": [{
            "part": "nodes.worker.effort", "earlier": default, "later": default,
        }]})
    );
    let arguments = ["compare", "fix", "--experiment", "later"];
    let comparison = document(&fixture, &arguments);
    assert_eq!(
        comparison["conditions"]["differences"],
        json!([{
            "part": "nodes.worker.resolvedModels",
            "inFingerprint": true,
            "baseline": [{"state": "known", "value": earlier, "samples": 2}],
            "compared": [{"state": "known", "value": later, "samples": 1}],
        }])
    );
    assert_eq!(
        comparison["conditions"]["unconfirmed"],
        json!([{
            "part": "nodes.worker.effort",
            "inFingerprint": true,
            "baseline": [{"state": "harness_default", "samples": 2}],
            "compared": [{"state": "harness_default", "samples": 1}],
        }])
    );
    let (plain, _) = shown(&fixture, &[&arguments[..], &["--as-text"]].concat());
    let line = "\nnodes.worker.resolvedModels           claude-opus-5-6     claude-opus-5-7\n";
    assert_contains(&plain, &[line]);
}

#[test]
fn a_comparison_without_a_baseline_or_experiment_names_the_way_out() {
    let fixture = Fixture::new();
    let renew = "`zeroshot bench run fix`";
    let problem = refused(&fixture, &["compare", "fix"]);
    assert_contains(&problem, &["stale", "no older one", renew]);

    let stored = fixture.sampled(&[]);
    assert_contains(
        &refused(&fixture, &["compare", "fix"]),
        &["no earlier baseline", renew],
    );
    let mut old = stored.sample.clone();
    fs::remove_dir_all(&stored.folder).assert_value();
    copied(&fixture, &old, (1, days_ago(30)));
    copied(&fixture, &old, (2, days_ago(20)));
    old["role"] = json!("experiment");
    old["experiment"] = json!("terse prompt");
    copied(&fixture, &old, (3, days_ago(1)));

    let compare = ["compare", "fix", "--experiment", "terse prompt"];
    let problem = refused(&fixture, &compare);
    assert_contains(&problem, &["stale", "last 7 days", renew, "`--window 21`"]);
    shown(&fixture, &[&compare[..], &["--window", "21"]].concat());
    assert_contains(
        &refused(&fixture, &["compare", "fix"]),
        &["stale", "`--window 31`"],
    );
    shown(&fixture, &["compare", "fix", "--window", "31"]);

    let problem = refused(&fixture, &["compare", "fix", "--experiment", "it's new"]);
    assert_contains(
        &problem,
        &[
            "\"it's new\"",
            "\"terse prompt\"",
            r"`zeroshot bench run fix --experiment 'it'\''s new'`",
        ],
    );
    // The same samples solved another task than the one that the file has now.
    fixture.scenario("fix", json!({"input": "another task"}));
    let problem = refused(&fixture, &compare);
    assert_contains(&problem, &["earlier version of the task"]);
    let problem = refused(&fixture, &["compare", "fix"]);
    assert_contains(&problem, &["stale", "solved another task"]);
}

#[test]
fn the_scenario_file_defines_the_task_but_not_the_history() {
    let fixture = Fixture::new();
    let missing = text(&fixture.bench_run(&["absent"]).stderr);
    for command in ["history", "compare"] {
        assert_eq!(refused(&fixture, &[command, "absent"]), missing);
    }
    let filtered = ["history", "absent", "--tag", "build=1"];
    assert_eq!(refused(&fixture, &filtered), missing);
    let (empty, _) = shown(&fixture, &["history", "fix", "--as-text"]);
    assert_contains(&empty, &["0 samples", "`zeroshot bench run fix`"]);
    let empty = document(&fixture, &["history", "fix"]);
    assert_eq!(empty["samples"], json!([]));

    let record = fixture.sampled(&[]).sample;
    copied(&fixture, &record, (1, days_ago(1)));
    // Only a run needs its graph.
    fs::rename(
        fixture.repository.join("graph.json"),
        fixture.path("moved.json"),
    )
    .assert_value();
    shown(&fixture, &["compare", "fix", "--as-text"]);
    let file = fixture.repository.join(".zeroshot/benchmarks/fix.json");
    fs::write(&file, "{").assert_value();
    let problem = refused(&fixture, &["compare", "fix"]);
    assert_contains(&problem, &["scenario fix", "correct the file"]);
    fs::remove_file(&file).assert_value();
    let history = document(&fixture, &["history", "fix"]);
    assert_eq!(history["samples"].as_array().map(Vec::len), Some(2));
    let unmatched = ["history", "fix", "--experiment", "unknown"];
    let unmatched = document(&fixture, &unmatched);
    assert_eq!(unmatched["samples"], json!([]));
    let hint = unmatched["hint"].as_str().assert_value();
    assert_contains(hint, &["`zeroshot bench history fix`"]);
}

#[test]
fn stored_efforts_that_are_not_set_are_told_apart_and_stay_as_they_are() {
    let fixture = Fixture::new();
    let stored = fixture.sampled(&[]);
    fs::remove_dir_all(&stored.folder).assert_value();
    // As an earlier version stored them, which did not record the resolved models either.
    let earlier = |harness: &str, provider: &str| {
        let mut record = stored.sample.clone();
        let worker = &mut record["conditions"]["nodes"]["worker"];
        worker["harness"] = json!(harness);
        worker["provider"] = json!(provider);
        worker["effort"] = Value::Null;
        let fields = worker.as_object_mut().assert_value();
        fields.remove("resolvedModels").assert_value();
        record
    };
    let codex = earlier("codex", "openai");
    copied(&fixture, &codex, (1, days_ago(3)));
    let since = copied(&fixture, &codex, (2, days_ago(2)));
    copied(&fixture, &earlier("pi", "gateway"), (3, days_ago(1)));

    let history = document(&fixture, &["history", "fix"]);
    let samples = &history["samples"];
    assert_eq!(samples[1]["conditionsChange"], Value::Null);
    assert_eq!(samples[1]["fingerprint"], codex["fingerprint"]);
    let change = &samples[2]["conditionsChange"];
    assert_eq!(change["since"], json!(since));
    let effort = json!({
        "part": "nodes.worker.effort",
        "earlier": {"state": "harness_default"},
        "later": {"state": "reasoning_not_enabled"},
    });
    let differences = change["differences"].as_array().assert_value();
    assert!(differences.contains(&effort), "{change}");

    let comparison = document(&fixture, &["compare", "fix"]);
    let differences = comparison["conditions"]["differences"].as_array();
    let effort = json!({
        "part": "nodes.worker.effort",
        "inFingerprint": true,
        "baseline": [{"state": "harness_default", "samples": 2}],
        "compared": [{"state": "reasoning_not_enabled", "samples": 1}],
    });
    assert!(differences.assert_value().contains(&effort), "{comparison}");
    let (plain, _) = shown(&fixture, &["compare", "fix", "--as-text"]);
    let line =
        "\nnodes.worker.effort                   harness default     reasoning not enabled\n";
    assert_contains(&plain, &[line]);
}
