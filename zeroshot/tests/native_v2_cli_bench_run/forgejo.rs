//! `--allow-pr` with a self-hosted Forgejo, which is known only through an explicit selection.
use std::path::{Path, PathBuf};
use std::process::Output;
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
const API: &str = "/api/v1";
const REPOSITORY: &str = "/api/v1/repos/acme/widgets";

/// A Forgejo that answers for the bare repository and records what it was sent.
struct Forge {
    base: String,
    remote: PathBuf,
    requests: Mutex<Vec<String>>,
    created: Mutex<Vec<Value>>,
}

impl Forge {
    fn reply(&self, request: Request) -> Response {
        let path = request.uri.path();
        let line = format!("{} {path}", request.method);
        self.requests.lock().assert_value().push(line);
        let token = format!("token {TOKEN}");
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

    /// Runs the scenario `fix` with a login for `host`.
    fn bench_run(&self, options: &[&str], host: &str) -> Output {
        let arguments = [&["bench", "run", "fix"], options].concat();
        let certificates: &Path = &self.certificates;
        self.published
            .fixture
            .command(&arguments)
            .env("SSL_CERT_FILE", certificates)
            .env("FORGEJO_HOST", host)
            .env("FORGEJO_TOKEN", TOKEN)
            .output()
            .assert_value()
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
    let link = format!("{base}/acme/widgets/pulls/7");
    assert_eq!(delivery["pullRequest"], link);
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
