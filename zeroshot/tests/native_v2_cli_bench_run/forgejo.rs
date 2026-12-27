//! `--allow-pr` with a self-hosted Forgejo, which is known only through an explicit selection.
use std::path::{Path, PathBuf};
use std::io::Write as _;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

use openengine_cluster_testkit::assertions::AssertValue;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;

use super::delivery::Published;
use super::fixture::{Stored, try_git};

#[allow(dead_code)]
#[path = "../../src/source_code/adapters/core/tests/http_fixture.rs"]
mod http_fixture;
use http_fixture::{IntoResponse, Json, Request, Response};

const TOKEN: &str = "fixture-forgejo-token";
const RENEWED_TOKEN: &str = "renewed-forgejo-token";
const API: &str = "/api/v1";
const REPOSITORY: &str = "/api/v1/repos/acme/widgets";

/// A Forgejo that answers for the bare repository and records what it was sent.
struct Forge {
    base: String,
    remote: PathBuf,
    /// Once this file exists, only the renewed token is valid.
    renewed: PathBuf,
    requests: Mutex<Vec<String>>,
    created: Mutex<Vec<Value>>,
}

impl Forge {
    fn reply(&self, request: Request) -> Response {
        let path = request.uri.path();
        let line = format!("{} {path}", request.method);
        self.requests.lock().assert_value().push(line);
        let valid = if self.renewed.exists() {
            RENEWED_TOKEN
        } else {
            TOKEN
        };
        let token = format!("token {valid}");
        if request
            .headers
            .get("authorization")
            .is_none_or(|sent| *sent != token)
        {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        if request.method == Method::POST {
            return self.create(&request.body);
        }
        if let Some(branch) = path.strip_prefix(&format!("{REPOSITORY}/branches/")) {
            return match self.head(branch) {
                Some(head) => Json(json!({"name": branch, "commit": {"id": head}})).into_response(),
                None => StatusCode::NOT_FOUND.into_response(),
            };
        }
        match path.strip_prefix(API).unwrap_or_default() {
            "/version" => Json(json!({"version": "16.0.0"})).into_response(),
            "/user" => Json(json!({"login": "somebody"})).into_response(),
            "/repos/acme/widgets" => Json(json!({
                "full_name": "acme/widgets",
                "html_url": format!("{}/acme/widgets", self.base),
                "permissions": {"pull": true, "push": true},
            }))
            .into_response(),
            "/repos/acme/widgets/pulls" => {
                Json(json!([])).into_response().header("x-total-count", "0")
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }

    fn head(&self, branch: &str) -> Option<String> {
        let name = format!("refs/heads/{branch}");
        let output = try_git(&self.remote, &["rev-parse", "--verify", "--quiet", &name]);
        let head = String::from_utf8(output.stdout).assert_value();
        output.status.success().then(|| head.trim().to_owned())
    }

    fn create(&self, body: &[u8]) -> Response {
        let sent: Value = serde_json::from_slice(body).assert_value();
        let text = |field: &str| sent[field].as_str().assert_value().to_owned();
        let branch = |name: String| {
            json!({
                "label": name,
                "ref": name,
                "sha": self.head(&name),
                "repo": {"full_name": "acme/widgets"},
            })
        };
        let created = json!({
            "number": 7,
            "state": "open",
            "title": text("title"),
            "body": text("body"),
            "draft": text("title").starts_with("WIP: "),
            "head": branch(text("head")),
            "base": branch(text("base")),
        });
        self.created.lock().assert_value().push(sent);
        Json(created).into_response()
    }
}

/// A fixture whose `origin` is hosted by a [`Forge`] with a certificate of its own.
struct Hosted {
    published: Published,
    forge: Arc<Forge>,
    certificates: PathBuf,
    _server: Runtime,
}

impl Hosted {
    fn new() -> Self {
        let server = Runtime::new().assert_value();
        let listener = server
            .block_on(TcpListener::bind("127.0.0.1:0"))
            .assert_value();
        let base = format!("https://{}", listener.local_addr().assert_value());
        let published = Published::at(&format!("{base}/acme/widgets.git"));
        let forge = Arc::new(Forge {
            base,
            remote: published.remote.clone(),
            renewed: published.fixture.path("record/renewed"),
            requests: Mutex::default(),
            created: Mutex::default(),
        });
        let certificates = published.fixture.path("forge-ca.pem");
        let tls = http_fixture::loopback_tls(&certificates);
        let replying = forge.clone();
        server.spawn(http_fixture::serve_tls(listener, tls, move |request| {
            replying.reply(request)
        }));
        Self {
            published,
            forge,
            certificates,
            _server: server,
        }
    }

    fn selection(&self) -> [&str; 5] {
        let base = self.forge.base.as_str();
        let provider = "source.forgejo";
        [
            "--allow-pr",
            "--source-provider",
            provider,
            "--source-base-url",
            base,
        ]
    }

    /// Runs the scenario `fix` without a login in the environment.
    fn command(&self, options: &[&str]) -> Command {
        let arguments = [&["bench", "run", "fix"], options].concat();
        let certificates: &Path = &self.certificates;
        let mut command = self.published.fixture.command(&arguments);
        command.env("SSL_CERT_FILE", certificates);
        command
    }

    /// Runs the scenario `fix` with a login for `host`.
    fn bench_run(&self, options: &[&str], host: &str) -> Output {
        self.command(options)
            .env("FORGEJO_HOST", host)
            .env("FORGEJO_TOKEN", TOKEN)
            .output()
            .assert_value()
    }

    /// Saves the connection that a local run uses for Forgejo by default.
    fn save_connection(&self, fields: &Value) {
        let mut saving = self
            .published
            .fixture
            .command(&["connection", "set", "forgejo", "--json-stdin"])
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

    fn assert_pull_request(&self, stored: &Stored) {
        let link = format!("{}/acme/widgets/pulls/7", self.forge.base);
        assert_eq!(stored.sample["delivery"]["pullRequest"], link);
    }

    /// The problem of a command that contacted neither the forge nor the agent.
    fn refused(&self, options: &[&str], host: &str) -> String {
        let output = self.bench_run(options, host);
        assert!(!output.status.success(), "{output:?}");
        assert_eq!(self.published.fixture.turns(), 0);
        assert_eq!(self.published.received(), Vec::<String>::new());
        let requests = self.forge.requests.lock().assert_value();
        assert_eq!(*requests, Vec::<String>::new());
        String::from_utf8(output.stderr).assert_value()
    }
}

#[test]
fn a_selected_forgejo_receives_a_draft_pull_request_on_the_base_branch() {
    let hosted = Hosted::new();
    let base = &hosted.forge.base;

    let stored = Stored::printed(&hosted.bench_run(&hosted.selection(), base));

    let (branch, head) = (stored.text("branch"), stored.text("headCommit"));
    let start = &hosted.published.fixture.start;
    let mut expected = [
        format!("refs/heads/zeroshot-bench/fix/base {start}"),
        format!("refs/heads/{branch} {head}"),
    ];
    expected.sort();
    assert_eq!(hosted.published.received(), expected);
    let delivery = &stored.sample["delivery"];
    assert_eq!(delivery["remoteBranch"], branch);
    assert_eq!(stored.sample["conditions"]["delivery"], "pull_request");
    hosted.assert_pull_request(&stored);
    let created = hosted.forge.created.lock().assert_value();
    let [request] = created.as_slice() else {
        panic!("one pull request is expected: {created:?}");
    };
    let title = format!("WIP: [Benchmark] fix {}", stored.text("id"));
    assert_eq!(request["title"], title);
    assert_eq!(request["base"], "zeroshot-bench/fix/base");
    assert_eq!(request["head"], branch);
}

#[test]
fn a_forgejo_that_is_not_selected_is_refused_with_the_options_to_select_it() {
    let hosted = Hosted::new();

    let problem = hosted.refused(&["--allow-pr"], &hosted.forge.base);

    for part in [
        "--source-provider",
        "--source-base-url",
        "source.forgejo",
        "`--push`",
    ] {
        assert!(problem.contains(part), "{part}: {problem}");
    }
}

#[test]
fn a_selection_that_fits_neither_the_remote_nor_the_login_is_refused() {
    let hosted = Hosted::new();
    let mut elsewhere = hosted.selection();
    elsewhere[4] = "https://forge.example.invalid";
    let problem = hosted.refused(&elsewhere, elsewhere[4]);
    assert!(
        problem.contains("does not match its Git remote"),
        "{problem}"
    );

    let problem = hosted.refused(&hosted.selection(), "https://forge.example.invalid");
    assert!(
        problem.contains("FORGEJO_HOST and FORGEJO_TOKEN"),
        "{problem}"
    );
    assert!(!problem.contains(TOKEN), "{problem}");
}

#[test]
fn a_saved_connection_opens_the_pull_request_and_wins_over_the_environment() {
    let hosted = Hosted::new();
    hosted.save_connection(&json!({"FORGEJO_TOKEN": TOKEN}));

    let output = hosted.command(&hosted.selection()).output().assert_value();
    hosted.assert_pull_request(&Stored::printed(&output));

    // The second sample also finds the base branch of the first one.
    let output = hosted
        .command(&hosted.selection())
        .env("FORGEJO_HOST", &hosted.forge.base)
        .env("FORGEJO_TOKEN", "another-token")
        .output()
        .assert_value();
    hosted.assert_pull_request(&Stored::printed(&output));
    assert_eq!(hosted.published.received().len(), 3);
}

#[test]
fn a_saved_connection_without_its_field_is_refused_and_not_replaced() {
    let hosted = Hosted::new();
    hosted.save_connection(&json!({"ANOTHER_FIELD": "private-value"}));

    let problem = hosted.refused(&hosted.selection(), &hosted.forge.base);

    for part in ["connection forgejo", "FORGEJO_TOKEN"] {
        assert!(problem.contains(part), "{part}: {problem}");
    }
    assert!(!problem.contains("private-value"), "{problem}");
}

#[test]
fn a_login_that_changes_during_the_run_is_read_again_for_the_delivery() {
    let hosted = Hosted::new();
    let fixture = &hosted.published.fixture;
    let saved = fixture.path("state/connections.json");
    let renewed = fixture.path("renewed.json");
    hosted.save_connection(&json!({"FORGEJO_TOKEN": RENEWED_TOKEN}));
    std::fs::copy(&saved, &renewed).assert_value();
    hosted.save_connection(&json!({"FORGEJO_TOKEN": TOKEN}));
    fixture.agent(&format!(
        "echo made > added.txt; cat '{}' > '{}'; touch \"$RECORD/renewed\"",
        renewed.display(),
        saved.display()
    ));

    let output = hosted.command(&hosted.selection()).output().assert_value();

    hosted.assert_pull_request(&Stored::printed(&output));
}

#[test]
fn a_login_that_disappears_during_the_run_stops_the_delivery_before_the_push() {
    let hosted = Hosted::new();
    let fixture = &hosted.published.fixture;
    hosted.save_connection(&json!({"FORGEJO_TOKEN": TOKEN}));
    let saved = fixture.path("state/connections.json");
    fixture.agent(&format!("echo made > added.txt; rm '{}'", saved.display()));

    let output = hosted.command(&hosted.selection()).output().assert_value();

    let stored = Stored::incomplete(&output);
    let push = format!("git push {}", hosted.forge.base);
    for part in [
        "nothing was pushed",
        "zeroshot connection set forgejo --field FORGEJO_TOKEN",
        &push,
    ] {
        assert!(stored.errors.contains(part), "{part}: {}", stored.errors);
    }
    assert_eq!(stored.sample["delivery"]["remoteBranch"], Value::Null);
    assert_eq!(hosted.published.received(), Vec::<String>::new());
}

#[test]
fn a_moved_base_branch_or_a_rejected_login_is_refused_before_the_warm_up() {
    let hosted = Hosted::new();
    let options = [&hosted.selection()[..], &["--warmup"]].concat();
    let base = "zeroshot-bench/fix/base";
    hosted.published.remote_git(&["branch", base, "trunk"]);
    let before = hosted.published.received();
    for (token, expected) in [(TOKEN, base), ("rejected-token", "has no access to")] {
        let output = hosted
            .command(&options)
            .env("FORGEJO_HOST", &hosted.forge.base)
            .env("FORGEJO_TOKEN", token)
            .output()
            .assert_value();
        assert!(!output.status.success(), "{output:?}");
        let problem = String::from_utf8(output.stderr).assert_value();
        assert!(problem.contains(expected), "{expected}: {problem}");
        assert!(!problem.contains(token), "{problem}");
        assert_eq!(hosted.published.fixture.turns(), 0);
        assert_eq!(hosted.published.received(), before);
    }
}
