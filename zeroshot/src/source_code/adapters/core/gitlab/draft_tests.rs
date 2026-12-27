use super::*;

fn draft_request() -> SourceReviewRequest {
    SourceReviewRequest {
        draft: true,
        ..request()
    }
}

/// The bodies of all creations.
fn created(fixture: &Fixture) -> Vec<Value> {
    let state = fixture.state.lock().unwrap();
    let creations = state
        .calls
        .iter()
        .filter(|(method, path, _)| method == "POST" && path.ends_with("/merge_requests"));
    creations.map(|(_, _, body)| body.clone()).collect()
}

async fn open(fixture: &Fixture, request: &SourceReviewRequest) {
    let receipt = fixture
        .authority
        .open_or_update_review(request, credential())
        .await
        .unwrap();
    assert_eq!(receipt.review_id, "17");
}

#[tokio::test]
async fn a_requested_draft_is_created_once_and_stays_a_draft() {
    for lost in [false, true] {
        let fixture = Fixture::new().await;
        fixture.state.lock().unwrap().lose_create = lost;
        let request = draft_request();
        let title = format!("Draft: {}", request.title);

        open(&fixture, &request).await;
        open(&fixture, &request).await;

        let created = created(&fixture);
        assert_eq!(created.len(), 1, "{created:?}");
        assert_eq!(created[0]["title"], title);
        assert_eq!(fixture.writes("/merge_requests/17"), 0);

        // New text is written, and the merge request is still a draft with its title.
        let updated = SourceReviewRequest {
            description: "Updated report.".into(),
            ..draft_request()
        };
        open(&fixture, &updated).await;
        assert_eq!(fixture.writes("/merge_requests/17"), 1);
        let review = fixture.state.lock().unwrap().review.clone().unwrap();
        assert_eq!(review["title"], title);
        assert_eq!(review["draft"], true);
    }
}

#[tokio::test]
async fn the_draft_prefix_fits_into_the_title_limit() {
    let fixture = Fixture::new().await;
    let request = SourceReviewRequest {
        title: "a".repeat(300),
        ..draft_request()
    };
    open(&fixture, &request).await;
    open(&fixture, &request).await;
    let created = created(&fixture);
    assert_eq!(created.len(), 1, "{created:?}");
    assert_eq!(created[0]["title"], format!("Draft: {}", "a".repeat(248)));
}

#[tokio::test]
async fn a_draft_that_gitlab_does_not_confirm_is_an_error() {
    let fixture = Fixture::new().await;
    fixture.state.lock().unwrap().ignore_draft = true;
    let error = fixture
        .authority
        .open_or_update_review(&draft_request(), credential())
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("as the requested draft"),
        "{error}"
    );
}

#[tokio::test]
async fn a_review_without_a_draft_request_sends_the_same_fields_as_before() {
    let fixture = Fixture::new().await;
    let request = request();
    open(&fixture, &request).await;
    let expected = json!({
        "source_branch": request.head_branch,
        "target_branch": request.target.target_branch,
        "title": request.title,
        "description": format!(
            "{DELIVERY_GENERATED_BODY_START}\n{}\n{DELIVERY_GENERATED_BODY_END}",
            request.description
        ),
    });
    assert_eq!(created(&fixture), [expected]);
}
