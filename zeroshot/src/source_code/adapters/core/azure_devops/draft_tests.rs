//! Creation of a pull request on a loopback Azure DevOps Server collection.
use std::collections::BTreeMap;
use reqwest::StatusCode;
use super::*;
use crate::source_code_provider::adapters::core::http_fixture::{
    self, IntoResponse, Json, Request, Response,
};

const PULLS: &str = "/collection/project/_apis/git/repositories/repo/pullRequests";

/// One repository with at most one pull request.
struct Server {
    web_url: String,
    /// `None` answers with the draft state that was requested.
    answered_draft: Option<bool>,
    lose_create: bool,
    pull: Option<Value>,
    writes: Vec<(Method, Value)>,
}

impl Server {
    fn repository(&self) -> Value {
        let mut repository = wire_pull()["repository"].clone();
        repository["webUrl"] = json!(self.web_url);
        repository
    }

    fn respond(&mut self, request: &Request) -> Response {
        let path = request.uri.path();
        if request.method != Method::GET {
            return self.write(request);
        }
        if path == format!("{PULLS}/5") {
            return self.pull.as_ref().map_or_else(
                || StatusCode::NOT_FOUND.into_response(),
                |pull| Json(pull).into_response(),
            );
        }
        if path == PULLS {
            return Json(json!({"value": self.pull.as_slice()})).into_response();
        }
        if path.ends_with("/repositories/repo/refs") {
            let head = json!({"name": "refs/heads/source", "objectId": "a".repeat(40)});
            return Json(json!({"value": [head]})).into_response();
        }
        if path.ends_with("/repositories/repo") {
            return Json(self.repository()).into_response();
        }
        StatusCode::NOT_FOUND.into_response()
    }

    fn write(&mut self, request: &Request) -> Response {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        self.writes.push((request.method.clone(), body.clone()));
        if request.method == Method::PATCH {
            let pull = self.pull.as_mut().unwrap();
            for (name, value) in body.as_object().unwrap() {
                pull[name] = value.clone();
            }
            return Json(pull).into_response();
        }
        let mut pull = wire_pull();
        pull["repository"] = self.repository();
        pull["title"] = body["title"].clone();
        pull["description"] = body["description"].clone();
        let requested = body["isDraft"] == true;
        pull["isDraft"] = json!(self.answered_draft.unwrap_or(requested));
        self.pull = Some(pull.clone());
        if self.lose_create {
            return Response::disconnected();
        }
        Json(pull).into_response()
    }
}

struct Fixture {
    authority: AzureDevOpsAuthority,
    server: Arc<Mutex<Server>>,
    serving: tokio::task::JoinHandle<()>,
    _root: tempfile::TempDir,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let ca = root.path().join("ca.pem");
        let (listener, _) = http_fixture::loopback().await;
        let collection = format!("https://{}/collection", listener.local_addr().unwrap());
        let server = Arc::new(Mutex::new(Server {
            web_url: format!("{collection}/project/_git/repo"),
            answered_draft: None,
            lose_create: false,
            pull: None,
            writes: Vec::new(),
        }));
        let tls = http_fixture::loopback_tls(&ca);
        let state = server.clone();
        let serving = tokio::spawn(http_fixture::serve_tls(listener, tls, move |request| {
            state.lock().unwrap().respond(&request)
        }));
        let network = ForgeNetwork::from_snapshot(&BTreeMap::from([(
            "SSL_CERT_FILE".into(),
            ca.display().to_string(),
        )]));
        let base = SourceForgeBaseUrl::new(collection).unwrap();
        Self {
            authority: AzureDevOpsAuthority::new(base, None, network).unwrap(),
            server,
            serving,
            _root: root,
        }
    }

    async fn open(
        &self,
        request: &SourceReviewRequest,
    ) -> Result<SourceReviewReceipt, SourceDeliveryError> {
        self.authority
            .open_or_update(request, SourceDeliveryCredential::token("test-token"))
            .await
    }

    fn writes(&self) -> Vec<(Method, Value)> {
        self.server.lock().unwrap().writes.clone()
    }
}

fn request(draft: bool) -> SourceReviewRequest {
    SourceReviewRequest {
        known_review: None,
        include_terminal_reviews: false,
        target: DeliveryTarget::new("project/repo", "main", "c".repeat(40)).unwrap(),
        head_branch: "source".into(),
        head_revision: "a".repeat(40),
        draft,
        title: "Review".into(),
        description: "Report.".into(),
        source_issue: None,
        issue_link: None,
    }
}

fn fields(request: &SourceReviewRequest) -> Value {
    json!({
        "title": request.title,
        "description": review_body::generated_description(request),
        "sourceRefName": "refs/heads/source",
        "targetRefName": "refs/heads/main",
    })
}

#[tokio::test]
async fn a_requested_draft_is_created_once_and_stays_a_draft() {
    for lost in [false, true] {
        let fixture = Fixture::new().await;
        fixture.server.lock().unwrap().lose_create = lost;
        let mut request = request(true);
        let mut expected = fields(&request);
        expected["isDraft"] = json!(true);

        assert_eq!(fixture.open(&request).await.unwrap().review_id, "5");
        assert_eq!(fixture.open(&request).await.unwrap().review_id, "5");
        assert_eq!(fixture.writes(), [(Method::POST, expected)]);

        // New text is written without a word about the draft state.
        request.description = "Updated report.".into();
        fixture.open(&request).await.unwrap();
        let (method, body) = fixture.writes().pop().unwrap();
        assert_eq!(method, Method::PATCH);
        assert_eq!(body.get("isDraft"), None);
        let pull = fixture.server.lock().unwrap().pull.clone().unwrap();
        assert_eq!(pull["isDraft"], true);
    }
}

#[tokio::test]
async fn a_draft_that_azure_does_not_confirm_is_an_error() {
    let fixture = Fixture::new().await;
    fixture.server.lock().unwrap().answered_draft = Some(false);
    let error = fixture.open(&request(true)).await.unwrap_err();
    assert!(
        error.to_string().contains("as the requested draft"),
        "{error}"
    );
}

#[tokio::test]
async fn a_review_without_a_draft_request_sends_the_same_fields_as_before() {
    let fixture = Fixture::new().await;
    let request = request(false);
    fixture.open(&request).await.unwrap();
    assert_eq!(fixture.writes(), [(Method::POST, fields(&request))]);
}
