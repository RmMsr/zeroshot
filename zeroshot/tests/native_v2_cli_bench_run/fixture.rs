//! A temporary repository, a private state folder and a fake Codex for `zeroshot bench run`.
use std::fs;
use std::io::{Read as _, Write as _};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use openengine_cluster_testkit::assertions::AssertValue;
use openengine_cluster_testkit::fixture::{TemporaryDirectory, python3_script, write_executable};
use serde_json::{Value, json};

#[path = "../support/local_graph.rs"]
mod local_graph;

pub(super) const DEADLINE: Duration = Duration::from_secs(120);
/// Well below the time limit of the agent, whose end would bring lines that were held back.
const LINE_DEADLINE: Duration = Duration::from_secs(10);

/// Only the source repository knows this text, so finding it in a run proves a leak.
pub(super) const LATER_WORK: &str = "only in later commits";

pub(super) struct Fixture {
    _directory: TemporaryDirectory,
    pub(super) repository: PathBuf,
    pub(super) start: String,
    pub(super) reference: String,
    pub(super) later: String,
}

impl Fixture {
    /// Four commits, of which the third one is replayed, and the scenario `fix`.
    pub(super) fn new() -> Self {
        let directory = TemporaryDirectory::for_test("zeroshot-bench-run");
        let root = fs::canonicalize(directory.as_path()).assert_value();
        for folder in ["checkout", "bin", "config", "record", "home"] {
            fs::create_dir(root.join(folder)).assert_value();
        }
        let agent = python3_script(include_str!("agent.py"));
        write_executable(&root.join("bin/codex"), agent.as_bytes(), 0o755).assert_value();
        let mut fixture = Self {
            _directory: directory,
            repository: root.join("checkout"),
            start: String::new(),
            reference: String::new(),
            later: String::new(),
        };
        fixture.git(&["init", "--quiet", "--initial-branch=trunk"]);
        fixture.commit("root", "seed.txt", "root\n");
        fixture.start = fixture.commit("start", "seed.txt", "seed\n");
        fixture.reference = fixture.commit("the reference change", "seed.txt", LATER_WORK);
        fixture.later = fixture.commit("later work", "later.txt", LATER_WORK);
        fixture.git(&["tag", "v1"]);
        fixture.agent("printf 'made by the agent\\n' > added.txt");
        fixture.codex_version("0.178.0");
        fixture.write("graph.json", &local_graph::graph());
        fixture.write("runtime.json", &runtime());
        fixture.scenario("fix", json!({}));
        fixture
    }

    /// The same with a source repository whose history ends at the start commit.
    pub(super) fn shallow() -> Self {
        let fixture = Self::new();
        let complete = fixture.path("complete");
        let clone = fixture.path("clone");
        fs::rename(&fixture.repository, &complete).assert_value();
        let url = format!("file://{}", complete.display());
        let folder = clone.to_str().assert_value();
        git(&complete, &["clone", "--quiet", "--depth=3", &url, folder]);
        fs::rename(clone, &fixture.repository).assert_value();
        for name in ["graph.json", "runtime.json"] {
            fs::copy(complete.join(name), fixture.repository.join(name)).assert_value();
        }
        fixture.scenario("fix", json!({}));
        fixture
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.repository.parent().assert_value().join(name)
    }

    pub(super) fn write(&self, name: &str, value: &Value) {
        fs::write(self.repository.join(name), value.to_string()).assert_value();
    }

    pub(super) fn read(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.repository.join(name)).assert_value()).assert_value()
    }

    /// Shell commands that the agent runs in its workspace.
    pub(super) fn agent(&self, commands: &str) {
        fs::write(self.path("agent.sh"), commands).assert_value();
    }

    /// What the fake Codex reports as its version.
    pub(super) fn codex_version(&self, version: &str) {
        fs::write(self.path("version"), version).assert_value();
    }

    /// Installs a fake Claude Code, whose responses name `model`, and moves the agent node `node` of
    /// a runtime plan to it. The node asks for an alias.
    pub(super) fn claude(&self, (plan_file, node): (&str, &str), model: &str) {
        let agent = python3_script(include_str!("claude.py"));
        write_executable(&self.path("bin/claude"), agent.as_bytes(), 0o755).assert_value();
        self.save_connection("anthropic", &json!({"ANTHROPIC_API_KEY": "saved-key"}));
        let mut plan = self.read(plan_file);
        plan["harness"] = json!("claude");
        plan["provider"] = json!("anthropic");
        plan["nodes"][node] = json!({
            "kind": "agent",
            "model": "opus",
            "sessionScope": "execution",
            "connections": {"anthropic": ["ANTHROPIC_API_KEY"]},
        });
        self.write(plan_file, &plan);
        self.claude_model(model);
    }

    /// The model that the fake Claude Code names from now on.
    pub(super) fn claude_model(&self, model: &str) {
        fs::write(self.path("model"), model).assert_value();
    }

    /// Lets the fake Codex report a tool call: `timed` with its start and its end, or
    /// `completed-only`.
    pub(super) fn tool(&self, mode: &str) {
        fs::write(self.path("tool"), mode).assert_value();
    }

    /// Something that the agent or the fake Codex stored outside the workspace.
    pub(super) fn recorded(&self, name: &str) -> String {
        fs::read_to_string(self.path("record").join(name)).assert_value_with(name)
    }

    pub(super) fn turns(&self) -> usize {
        fs::read_dir(self.path("record"))
            .assert_value()
            .filter(|entry| {
                let name = entry.as_ref().assert_value().file_name();
                name.to_string_lossy().starts_with("prompt-")
            })
            .count()
    }

    /// Writes a scenario with the fixture's graph and runtime; a null field is left out.
    pub(super) fn scenario(&self, name: &str, fields: Value) {
        let mut scenario = json!({
            "schema": "zeroshot.benchmark-scenario/v1",
            "startCommit": self.start,
            "referenceCommit": self.reference,
            "input": null,
            "graph": "graph.json",
            "runtimePlan": "runtime.json",
        });
        let object = scenario.as_object_mut().assert_value();
        for (field, value) in fields.as_object().assert_value() {
            if value.is_null() {
                object.remove(field);
            } else {
                object.insert(field.clone(), value.clone());
            }
        }
        let folder = self.repository.join(".zeroshot/benchmarks");
        fs::create_dir_all(&folder).assert_value();
        fs::write(folder.join(format!("{name}.json")), scenario.to_string()).assert_value();
    }

    pub(super) fn commit(&self, message: &str, file: &str, contents: &str) -> String {
        fs::write(self.repository.join(file), contents).assert_value();
        self.git(&["add", "--", file]);
        self.git(&["commit", "--quiet", "--message", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    pub(super) fn git(&self, arguments: &[&str]) -> String {
        git(&self.repository, arguments)
    }

    /// The shipped binary with only the variables that a local run needs.
    pub(super) fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zeroshot"));
        let search = std::env::join_paths(std::iter::once(self.path("bin")).chain(
            std::env::split_paths(&std::env::var_os("PATH").assert_value()),
        ))
        .assert_value();
        git_environment(command.env_clear())
            .current_dir(&self.repository)
            .env("PATH", search)
            .env("HOME", self.path("home"))
            .env("ZEROSHOT_STATE_DIR", self.path("state"))
            .env("ZEROSHOT_CONFIG_DIR", self.path("config"))
            .env("OPENAI_API_KEY", "local-declared-key")
            .args(arguments);
        if let Some(folder) = std::env::var_os("TMPDIR") {
            command.env("TMPDIR", folder);
        }
        command
    }

    pub(super) fn zeroshot(&self, arguments: &[&str]) -> Output {
        self.command(arguments).output().assert_value()
    }

    pub(super) fn bench_run(&self, arguments: &[&str]) -> Output {
        let mut command = vec!["bench", "run"];
        command.extend(arguments);
        self.zeroshot(&command)
    }

    pub(super) fn save_connection(&self, name: &str, fields: &Value) {
        let mut saving = self
            .command(&["connection", "set", name, "--json-stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .assert_value();
        let mut input = saving.stdin.take().assert_value();
        input
            .write_all(fields.to_string().as_bytes())
            .assert_value();
        drop(input);
        assert!(saving.wait().assert_value().success());
    }

    /// Runs the scenario `fix` to a stored sample.
    pub(super) fn sampled(&self, options: &[&str]) -> Stored {
        let mut arguments = vec!["fix"];
        arguments.extend(options);
        Stored::printed(&self.bench_run(&arguments))
    }

    /// Runs a scenario that must be refused before anything starts.
    pub(super) fn refused(&self, arguments: &[&str]) -> String {
        let output = self.bench_run(arguments);
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(self.turns(), 0);
        assert!(!self.path("state/runs").exists());
        assert_eq!(self.checkouts(), Vec::<PathBuf>::new());
        assert_eq!(self.stored(), Vec::<PathBuf>::new());
        String::from_utf8(output.stderr).assert_value()
    }

    pub(super) fn checkouts(&self) -> Vec<PathBuf> {
        entries(&self.path("state-worktrees/benchmarks"))
    }

    /// Folders of all samples of the scenario `fix`.
    pub(super) fn stored(&self) -> Vec<PathBuf> {
        entries(&self.path("state/benchmarks/fix"))
    }

    /// The record of the only stored sample.
    pub(super) fn only_sample(&self) -> Value {
        let [folder] = self.stored().try_into().assert_value();
        stored_sample(&folder)
    }

    pub(super) fn result_branches(&self) -> Vec<String> {
        let pattern = "refs/heads/zeroshot-bench/";
        self.git(&["for-each-ref", "--format=%(refname:short)", pattern])
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Starts a benchmark and waits until the agent has recorded `marker`.
    pub(super) fn started(&self, arguments: &[&str], marker: &str) -> Started {
        self.waiting(&[&["bench", "run", "fix"], arguments].concat(), marker)
    }

    /// The same for any command.
    pub(super) fn waiting(&self, arguments: &[&str], marker: &str) -> Started {
        self.writing_to(Stdio::piped(), arguments, marker)
    }

    /// The same with a stdout of the test's own.
    pub(super) fn writing_to(&self, stdout: Stdio, arguments: &[&str], marker: &str) -> Started {
        let child = self
            .command(arguments)
            .stdout(stdout)
            .stderr(Stdio::piped())
            .spawn()
            .assert_value();
        let mut started = Started { child };
        let path = self.path("record").join(marker);
        started.wait_for(&path);
        started
    }

    /// Controllers of all runs that this fixture has started.
    pub(super) fn controllers(&self) -> Vec<u32> {
        entries(&self.path("state/runs"))
            .iter()
            .filter_map(|run| fs::read(run.join("controller.ready.json")).ok())
            .filter_map(|ready| serde_json::from_slice::<Value>(&ready).ok())
            .filter_map(|ready| u32::try_from(ready["pid"].as_u64()?).ok())
            .collect()
    }

    fn agents(&self) -> Vec<u32> {
        entries(&self.path("record"))
            .iter()
            .filter(|path| {
                let name = path.file_name().assert_value().to_string_lossy();
                name.starts_with("pid-") || name.starts_with("child-")
            })
            .filter_map(|path| fs::read_to_string(path).ok()?.trim().parse().ok())
            .collect()
    }

    pub(super) fn assert_no_process_left(&self) {
        let processes = [self.controllers(), self.agents()].concat();
        assert!(!processes.is_empty());
        let deadline = Instant::now() + Duration::from_secs(20);
        while let Some(process) = processes.iter().find(|process| exists(**process)) {
            assert!(
                Instant::now() < deadline,
                "process {process} is still there"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for process in [self.controllers(), self.agents()].concat() {
            let _ = signal(process, libc::SIGKILL);
        }
    }
}

/// A benchmark command that is still working.
pub(super) struct Started {
    child: std::process::Child,
}

impl Started {
    pub(super) fn wait_for(&mut self, path: &Path) {
        self.wait_until(&path.display().to_string(), || path.exists());
    }

    /// Waits for something that must appear while the command still works.
    pub(super) fn wait_until(&mut self, what: &str, appeared: impl Fn() -> bool) {
        let deadline = Instant::now() + DEADLINE;
        while !appeared() {
            if self.child.try_wait().assert_value().is_some() || Instant::now() > deadline {
                let _ = self.child.kill();
                let mut errors = String::new();
                let stderr = self.child.stderr.as_mut().assert_value();
                stderr.read_to_string(&mut errors).assert_value();
                panic!("{what} never appeared: {errors}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub(super) fn interrupt(&self) {
        self.signal(libc::SIGINT);
    }

    pub(super) fn signal(&self, value: i32) {
        signal(self.child.id(), value).assert_value();
    }

    /// The next line of stdout, which must come while the command still works.
    pub(super) fn line(&mut self) -> Value {
        let deadline = Instant::now() + LINE_DEADLINE;
        let mut line = Vec::new();
        let stdout = self.child.stdout.as_mut().assert_value();
        // Byte by byte, because a buffer would keep what the next reader needs.
        let mut byte = [0];
        while byte != *b"\n" {
            assert!(
                readable(stdout, deadline),
                "no complete line on stdout within {LINE_DEADLINE:?}, only {:?}",
                String::from_utf8_lossy(&line)
            );
            stdout.read_exact(&mut byte).assert_value();
            line.extend(byte);
        }
        serde_json::from_slice(&line).assert_value()
    }

    /// Nobody reads stdout any more.
    pub(super) fn close_stdout(&mut self) {
        drop(self.child.stdout.take());
    }

    pub(super) fn finish(self) -> Output {
        self.child.wait_with_output().assert_value()
    }
}

/// Whether something, or the end, can be read before the deadline.
fn readable(source: &impl AsRawFd, deadline: Instant) -> bool {
    let left = deadline.saturating_duration_since(Instant::now());
    let left = i32::try_from(left.as_millis()).assert_value();
    let mut request = libc::pollfd {
        fd: source.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: the pointer is valid for the one entry that the call is told about.
    let ready = unsafe { libc::poll(&raw mut request, 1, left) };
    assert!(ready >= 0, "{}", std::io::Error::last_os_error());
    ready > 0
}

/// The lines that `bench run` wrote. Each is one JSON object.
pub(super) fn lines(output: &Output) -> Vec<Value> {
    let text = std::str::from_utf8(&output.stdout).assert_value();
    assert!(text.is_empty() || text.ends_with('\n'), "{text}");
    text.lines()
        .map(|line| {
            let line: Value = serde_json::from_str(line).assert_value_with(line);
            assert!(line.is_object(), "{line}");
            line
        })
        .collect()
}

fn stored_sample(folder: &Path) -> Value {
    let record = fs::read(folder.join("sample.json")).assert_value();
    serde_json::from_slice(&record).assert_value()
}

fn is_document(line: &Value) -> bool {
    line.get("path").is_some() || line.get("sample").is_some()
}

/// The lines of a command that stored no sample, or could not tell about it.
pub(super) fn only_events(output: &Output) -> Vec<Value> {
    let events = lines(output);
    assert!(!events.iter().any(is_document), "{events:?}");
    events
}

/// The sample that a successful command printed, after comparing it with the stored record.
pub(super) struct Stored {
    /// All lines before the one with the sample.
    pub(super) events: Vec<Value>,
    pub(super) folder: PathBuf,
    pub(super) sample: Value,
    pub(super) errors: String,
}

impl Stored {
    pub(super) fn printed(output: &Output) -> Self {
        let errors = String::from_utf8(output.stderr.clone()).assert_value();
        assert!(output.status.success(), "{errors}");
        Self::read(output, errors)
    }

    /// The same for a command that stored a sample but failed afterwards.
    pub(super) fn incomplete(output: &Output) -> Self {
        let errors = String::from_utf8(output.stderr.clone()).assert_value();
        assert!(!output.status.success(), "{errors}");
        Self::read(output, errors)
    }

    fn read(output: &Output, errors: String) -> Self {
        let mut events = lines(output);
        let printed = events.pop().assert_value_with(&errors);
        assert!(!events.iter().any(is_document), "{events:?}");
        let folder = PathBuf::from(printed["path"].as_str().assert_value());
        let sample = stored_sample(&folder);
        assert_eq!(printed, json!({"path": folder, "sample": sample}));
        Self {
            events,
            folder,
            sample,
            errors,
        }
    }

    pub(super) fn text(&self, field: &str) -> &str {
        self.sample[field].as_str().assert_value_with(field)
    }

    /// The events that report the start of a stage.
    pub(super) fn stages(&self) -> Vec<&Value> {
        self.events
            .iter()
            .filter(|line| line["event"] == "stage_started")
            .collect()
    }

    pub(super) fn patch(&self) -> PathBuf {
        self.folder.join("result.patch")
    }

    pub(super) fn assert_failed(&self, reason: &str) {
        let expected = json!({"status": "failed", "reason": reason});
        assert_eq!(self.sample["outcome"], expected, "{}", self.errors);
    }
}

pub(super) fn runtime() -> Value {
    json!({
        "harness": "codex",
        "provider": "openai",
        "size": "host",
        "workspaceCheckpoints": false,
        "activeMemory": {"repository": false, "graph": false},
        "nodes": {"worker": agent_binding()},
    })
}

pub(super) fn agent_binding() -> Value {
    json!({
        "kind": "agent",
        "model": "gpt-5.6",
        "effort": "high",
        "sessionScope": "execution",
        "connections": {"openai": ["OPENAI_API_KEY"]},
    })
}

/// Git without the configuration and identity of whoever runs the tests.
fn git_environment(command: &mut Command) -> &mut Command {
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
}

pub(super) fn try_git(directory: &Path, arguments: &[&str]) -> Output {
    let mut command = Command::new("git");
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").assert_value());
    git_environment(&mut command)
        .current_dir(directory)
        .args(arguments)
        .output()
        .assert_value()
}

pub(super) fn git(directory: &Path, arguments: &[&str]) -> String {
    let output = try_git(directory, arguments);
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).assert_value();
    text.trim_end().to_owned()
}

pub(super) fn entries(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries.map(|entry| entry.assert_value().path()).collect()
}

pub(super) fn signal(process: u32, value: i32) -> std::io::Result<()> {
    let process = i32::try_from(process).assert_value();
    // SAFETY: `kill` takes plain integers and touches no memory of this process.
    if unsafe { libc::kill(process, value) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// A zombie has ended; an enclosing process that adopted it may never collect it.
fn exists(process: u32) -> bool {
    let zombie = fs::read_to_string(format!("/proc/{process}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(") ")
            .is_some_and(|(_, fields)| fields.starts_with('Z'))
    });
    signal(process, 0).is_ok() && !zombie
}
