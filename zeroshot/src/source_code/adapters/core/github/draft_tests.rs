use super::*;
use crate::source_code_provider::adapters::core::http_fixture::{self, IntoResponse as _, Json};
use reqwest::StatusCode;

struct Opened {
    root: tempfile::TempDir,
    authority: GhCliDeliveryAuthority,
    request: SourceReviewRequest,
    exact: Value,
}

impl Opened {
    /// No pull request is open yet, and GitHub answers a creation with this draft state.
    fn new(requested: bool, answered: bool) -> Self {
        let root = tempfile::tempdir().assert_value();
        let mut request = test_review_request();
        request.include_terminal_reviews = false;
        request.draft = requested;
        let body = pull_request_body(&request).assert_value();
        let mut exact = review_wire(&request, Some(&request.title), Some(&body));
        exact["state"] = json!("open");
        exact["merged"] = json!(false);
        exact["draft"] = json!(answered);
        let authority = review_authority(root.path(), uniform_review_responses(json!([]), &exact));
        let opened = Self {
            root,
            authority,
            request,
            exact,
        };
        opened.list(json!([]));
        opened
    }

    fn list(&self, reviews: Value) {
        let path = self.root.path().join("active-reviews.json");
        std::fs::write(path, reviews.to_string()).assert_value();
    }

    async fn open(&self) -> Result<SourceReviewReceipt, SourceDeliveryError> {
        self.authority
            .open_or_update_review(&self.request, SourceDeliveryCredential::token("test-token"))
            .await
    }

    /// The test double turns every field of a JSON body into an argument, and records them all.
    fn calls(&self) -> String {
        std::fs::read_to_string(self.root.path().join("review-calls")).assert_value()
    }

    fn assert_created(&self, additional: &str) {
        let creation = format!(
            "pulls --method POST -f title={} -f body={} -f head={} -f base={}{additional} --header",
            self.request.title,
            pull_request_body(&self.request).assert_value(),
            self.request.head_branch,
            self.request.target.target_branch,
        );
        assert!(self.calls().contains(&creation), "{}", self.calls());
        assert_eq!(self.calls().matches("--method P").count(), 1);
    }
}

#[tokio::test]
async fn a_requested_draft_is_created_once_and_stays_a_draft() {
    let opened = Opened::new(true, true);
    assert_eq!(opened.open().await.assert_value().review_id, "17");
    opened.assert_created(" -F draft=true");

    opened.list(json!([opened.exact]));
    assert_eq!(opened.open().await.assert_value().review_id, "17");
    opened.assert_created(" -F draft=true");
}

#[tokio::test]
async fn a_draft_that_github_does_not_confirm_is_an_error() {
    let opened = Opened::new(true, false);
    let error = opened.open().await.assert_error();
    assert!(
        error.to_string().contains("not the requested draft"),
        "{error}"
    );
}

#[tokio::test]
async fn a_review_without_a_draft_request_sends_the_same_fields_as_before() {
    let opened = Opened::new(false, false);
    opened.open().await.assert_value();
    opened.assert_created("");
}

/// What GitHub does with a creation, and what a lookup of the PR finds afterwards.
#[derive(Clone, Copy)]
struct Creation {
    answer: fn() -> http_fixture::Response,
    /// Draft state of the PR, if there is one.
    created: Option<bool>,
    lookup_fails: bool,
}

/// Requests one draft from a GitHub without an open PR, and answers with the numbers of creations and
/// of list reads.
async fn request_draft(
    creation: Creation,
) -> (
    Result<SourceReviewReceipt, SourceDeliveryError>,
    (usize, usize),
) {
    let root = tempfile::tempdir().assert_value();
    let mut request = test_review_request();
    request.include_terminal_reviews = false;
    request.draft = true;
    let body = pull_request_body(&request).assert_value();
    let mut created = review_wire(&request, Some(&request.title), Some(&body));
    created["draft"] = json!(creation.created);
    let reference = json!({
        "ref": format!("refs/heads/{}", request.head_branch),
        "object": {"sha": request.head_revision, "type": "commit"},
    });
    let counts = Arc::new(std::sync::Mutex::new((0, 0)));
    let counted = counts.clone();
    let authority = super::merge_tests::http_authority(root.path(), move |sent| {
        let mut counts = counted.lock().assert_value();
        if sent.method == Method::POST {
            counts.0 += 1;
            return (creation.answer)();
        }
        if !sent.uri.path().ends_with("/pulls") {
            return Json(reference.clone()).into_response();
        }
        counts.1 += 1;
        if counts.0 > 0 && creation.lookup_fails {
            return StatusCode::BAD_GATEWAY.into_response();
        }
        let found = counts.0 > 0 && creation.created.is_some();
        Json(if found { json!([created]) } else { json!([]) }).into_response()
    });
    let opened = authority
        .open_or_update_review(&request, SourceDeliveryCredential::token("test-token"))
        .await;
    let counts = *counts.lock().assert_value();
    (opened, counts)
}

#[tokio::test]
async fn a_draft_whose_creation_had_no_clear_answer_is_adopted_without_a_second_one() {
    for answer in [
        http_fixture::Response::disconnected as fn() -> _,
        || StatusCode::BAD_GATEWAY.into_response(),
        || Json(json!({"unexpected": true})).into_response(),
        || http_fixture::Response::raw(b"{\"number\":".to_vec()),
    ] {
        let creation = Creation {
            answer,
            created: Some(true),
            lookup_fails: false,
        };
        let (opened, counts) = request_draft(creation).await;
        assert_eq!(opened.assert_value().review_id, "17");
        assert_eq!(counts, (1, 2));
    }
}

#[tokio::test]
async fn a_recovered_pull_request_that_is_no_draft_is_an_error() {
    let (opened, counts) = request_draft(Creation {
        answer: http_fixture::Response::disconnected,
        created: Some(false),
        lookup_fails: false,
    })
    .await;
    let error = opened.assert_error().to_string();
    assert!(error.contains("#17 is not the requested draft"), "{error}");
    assert_eq!(counts, (1, 2));
}

#[tokio::test]
async fn an_unrecovered_creation_keeps_its_own_error() {
    for lookup_fails in [false, true] {
        for (answer, retryable) in [
            (http_fixture::Response::disconnected as fn() -> _, false),
            (|| StatusCode::BAD_GATEWAY.into_response(), true),
        ] {
            let (opened, counts) = request_draft(Creation {
                answer,
                created: None,
                lookup_fails,
            })
            .await;
            let error = opened.assert_error();
            assert_eq!(error.retryable_operation(), retryable, "{error}");
            let text = error.to_string();
            assert!(text.contains("GitHub create PR"), "{text}");
            assert_eq!(
                text.contains("looking for it failed"),
                lookup_fails,
                "{text}"
            );
            assert_eq!(counts, (1, 2));
        }
    }
}

#[tokio::test]
async fn a_refused_creation_is_not_looked_up() {
    let (opened, counts) = request_draft(Creation {
        answer: || StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        created: Some(true),
        lookup_fails: false,
    })
    .await;
    assert_eq!(opened.assert_error().api_status(), Some(422));
    assert_eq!(counts, (1, 1));
}
