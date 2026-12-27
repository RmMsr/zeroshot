use super::*;

/// A pull request that this request creates or finds.
fn draft_pull(title: &str) -> Pull {
    let mut pull = pull(7);
    pull.title = title.to_owned();
    pull.body = generated(DESCRIPTION);
    pull.draft = true;
    pull
}

fn draft_request(title: &str) -> SourceReviewRequest {
    SourceReviewRequest {
        draft: true,
        ..review_request(&target(), title, DESCRIPTION)
    }
}

/// Forgejo has no open pull request and confirms the head branch.
fn queue_before_creation(fixture: &Fixture) {
    fixture
        .queue(version())
        .queue(page(0, Vec::new()))
        .queue(repository())
        .queue(branch(REVISION))
        .queue(repository())
        .queue(branch(REVISION));
}

#[tokio::test]
async fn a_requested_draft_is_created_once_and_stays_a_draft() {
    let title = format!("WIP: {TITLE}");
    for lost in [false, true] {
        let fixture = Fixture::new().await;
        let authority = authority(&fixture).await;
        let existing = draft_pull(&title);
        queue_before_creation(&fixture);
        if lost {
            // A header name the client rejects makes this response a transport failure.
            fixture
                .queue(Response::status(StatusCode::OK).header("x invalid", "value"))
                .queue(page(1, vec![pull_value(&existing)]));
        } else {
            fixture.queue(pull_response(&existing));
        }
        let request = draft_request(TITLE);
        let receipt = review::open_or_update(&authority, &request, credential())
            .await
            .assert_value();
        assert_eq!(receipt, review_receipt(7));
        let body = request_body(fixture.requests().assert_at(6));
        assert_eq!(body.assert_key("title"), &json!(title));

        fixture
            .queue(page(1, vec![pull_value(&existing)]))
            .queue(repository())
            .queue(branch(REVISION));
        let receipt = review::open_or_update(&authority, &request, credential())
            .await
            .assert_value();
        assert_eq!(receipt, review_receipt(7));
        assert_writes(&fixture.requests(), &[Method::POST]);
    }
}

#[tokio::test]
async fn the_draft_prefix_fits_into_the_title_limit() {
    let fixture = Fixture::new().await;
    let authority = authority(&fixture).await;
    let title = format!("WIP: {}", "a".repeat(250));
    queue_before_creation(&fixture);
    fixture.queue(pull_response(&draft_pull(&title)));
    let request = draft_request(&"a".repeat(300));
    review::open_or_update(&authority, &request, credential())
        .await
        .assert_value();
    let body = request_body(fixture.requests().assert_at(6));
    assert_eq!(body.assert_key("title"), &json!(title));
}

/// The server decides which prefixes make a draft.
#[tokio::test]
async fn a_draft_that_forgejo_does_not_confirm_is_an_error() {
    let fixture = Fixture::new().await;
    let authority = authority(&fixture).await;
    let mut created = draft_pull(&format!("WIP: {TITLE}"));
    created.draft = false;
    queue_before_creation(&fixture);
    fixture.queue(pull_response(&created));
    let error = review::open_or_update(&authority, &draft_request(TITLE), credential())
        .await
        .assert_error();
    assert!(
        error.to_string().contains("as the requested draft"),
        "{error}"
    );
}

#[tokio::test]
async fn a_review_without_a_draft_request_sends_the_same_fields_as_before() {
    let fixture = Fixture::new().await;
    let authority = authority(&fixture).await;
    let mut created = draft_pull(TITLE);
    created.draft = false;
    queue_before_creation(&fixture);
    fixture.queue(pull_response(&created));
    let request = review_request(&target(), TITLE, DESCRIPTION);
    review::open_or_update(&authority, &request, credential())
        .await
        .assert_value();
    let expected = json!({
        "title": TITLE,
        "body": generated(DESCRIPTION),
        "base": TARGET_BRANCH,
        "head": HEAD_BRANCH,
    });
    assert_eq!(request_body(fixture.requests().assert_at(6)), expected);
}
