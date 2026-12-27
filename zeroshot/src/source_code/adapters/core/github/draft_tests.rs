use super::*;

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
