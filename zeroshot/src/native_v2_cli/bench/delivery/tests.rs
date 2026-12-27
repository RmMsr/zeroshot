//! What a delivery asks of the forge, in which order, and what it reports when a step fails.
use std::collections::VecDeque;
use std::sync::Mutex;

use async_trait::async_trait;
use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
use serde_json::json;

use super::*;
use crate::source_code_provider::{
    SourceDeliverySnapshot, SourceHeadReconciliation, SourceMergeRequestOutcome,
    SourceReconciliationOutcome, SourceReviewCheckpoint, SourceReviewLinks,
    SourceReviewObservation, SourceReviewReceipt, SourceTargetIntegration,
    SourceTargetReconciliation,
};

const START: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const OTHER: &str = "cccccccccccccccccccccccccccccccccccccccc";
const BASE: &str = "zeroshot-bench/fix/base";
const BRANCH: &str = "zeroshot-bench/fix/sample-1";
const LINK: &str = "https://forge.example/acme/widgets/pull/7";
const TOKEN: &str = "private-forge-token";
/// It was valid at the checks before the runs.
const EARLIER_TOKEN: &str = "earlier-forge-token";

#[derive(Default)]
struct FakeForge {
    base: Option<&'static str>,
    refused_push: Option<&'static str>,
    reviews: Mutex<VecDeque<SourceDeliveryError>>,
    calls: Mutex<Vec<String>>,
    /// The token of every call.
    tokens: Mutex<Vec<String>>,
    opened: Mutex<Vec<SourceReviewRequest>>,
}

impl FakeForge {
    fn record(&self, call: String, credential: SourceDeliveryCredential<'_>) {
        self.calls.lock().assert_value().push(call);
        let token = credential.expose().to_owned();
        self.tokens.lock().assert_value().push(token);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().assert_value().clone()
    }
}

#[async_trait]
impl SourceDeliveryAuthority for FakeForge {
    fn review_links(
        &self,
        _: &SourceReviewReceipt,
    ) -> Result<Option<SourceReviewLinks>, SourceDeliveryError> {
        Ok(Some(SourceReviewLinks {
            url: LINK.to_owned(),
            commit_url: String::new(),
        }))
    }

    async fn observe_delivery(
        &self,
        request: SourceDeliveryRead<'_>,
        credential: SourceDeliveryCredential<'_>,
    ) -> Result<SourceDeliverySnapshot, SourceDeliveryError> {
        assert!(!request.include_review);
        self.record(format!("read {}", request.head_branch), credential);
        Ok(SourceDeliverySnapshot {
            review: None,
            head_revision: self.base.map(str::to_owned),
        })
    }

    async fn push_branch(
        &self,
        request: &SourcePushRequest,
        credential: SourceDeliveryCredential<'_>,
    ) -> Result<(), SourceDeliveryError> {
        let call = format!("push {} {}", request.head_branch, request.head_revision);
        self.record(call, credential);
        if self.refused_push == Some(request.head_branch.as_str()) {
            return Err(SourceDeliveryError::api(
                Some(403),
                format!("push refused for {TOKEN}, not {EARLIER_TOKEN}"),
            ));
        }
        Ok(())
    }

    async fn open_or_update_review(
        &self,
        request: &SourceReviewRequest,
        credential: SourceDeliveryCredential<'_>,
    ) -> Result<SourceReviewReceipt, SourceDeliveryError> {
        self.record("review".to_owned(), credential);
        self.opened.lock().assert_value().push(request.clone());
        match self.reviews.lock().assert_value().pop_front() {
            Some(error) => Err(error),
            None => Ok(SourceReviewReceipt::for_request(request, "7")),
        }
    }

    async fn reconcile_delivery_target(
        &self,
        _: SourceTargetReconciliation<'_>,
        _: SourceDeliveryCredential<'_>,
    ) -> Result<SourceTargetIntegration, SourceDeliveryError> {
        Err(SourceDeliveryError::Rejected)
    }

    async fn reconcile_delivery_head(
        &self,
        _: SourceHeadReconciliation<'_>,
        _: SourceDeliveryCredential<'_>,
    ) -> Result<SourceReconciliationOutcome, SourceDeliveryError> {
        Err(SourceDeliveryError::Rejected)
    }

    async fn inspect_review(
        &self,
        _: &SourceReviewReceipt,
        _: SourceDeliveryCredential<'_>,
    ) -> Result<SourceReviewObservation, SourceDeliveryError> {
        Err(SourceDeliveryError::Rejected)
    }

    async fn request_merge(
        &self,
        _: &SourceReviewReceipt,
        _: SourceDeliveryCredential<'_>,
        _: &dyn SourceReviewCheckpoint,
    ) -> Result<SourceMergeRequestOutcome, SourceDeliveryError> {
        Err(SourceDeliveryError::Rejected)
    }
}

/// One delivery of a result at `head`, with what it confirmed. All its calls use the login that is
/// valid now.
async fn deliver(
    forge: &Arc<FakeForge>,
    pull_request: bool,
    head: &str,
) -> (Result<(), String>, Delivery) {
    let state = tempfile::tempdir().assert_value();
    let login = pull_request.then(|| login(state.path(), Some(TOKEN)));
    let delivered = deliver_with(forge, login, head).await;
    let expected = if pull_request { TOKEN } else { "" };
    let tokens = forge.tokens.lock().assert_value();
    assert!(tokens.iter().all(|token| token == expected), "{tokens:?}");
    delivered
}

/// A login that has `token` since the runs, or none any more.
fn login(state: &Path, token: Option<&str>) -> ForgeLogin {
    let forge = json!({
        "provider": FORGEJO_PROVIDER_ID,
        "repository": "acme/widgets",
        "baseUrl": "https://forge.example",
    });
    let host = ("FORGEJO_HOST", "https://forge.example");
    ForgeLogin {
        forge: serde_json::from_value(forge).assert_value(),
        environment: std::iter::once(host)
            .chain(token.map(|token| ("FORGEJO_TOKEN", token)))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect(),
        invoking_directory: state.to_owned(),
        workspace: state.to_owned(),
        state_root: state.join("state"),
        checked: EARLIER_TOKEN.to_owned(),
    }
}

async fn deliver_with(
    forge: &Arc<FakeForge>,
    login: Option<ForgeLogin>,
    head: &str,
) -> (Result<(), String>, Delivery) {
    let destination = Destination {
        authority: forge.clone(),
        remote: "https://forge.example/acme/widgets.git".to_owned(),
        root: PathBuf::from("/repository"),
        scenario: "fix".to_owned(),
        base: DeliveryTarget::new("acme/widgets", BASE, START).assert_value(),
        login,
        network: ForgeNetwork::default(),
    };
    let head = SourceRevisionId::new(head).assert_value();
    let run = RunId::new("run-1");
    let outcome = Outcome::Failed {
        reason: "tests`failed".to_owned(),
    };
    let result = CollectedResult {
        sample: "sample-1",
        branch: BRANCH,
        head: &head,
        run: &run,
        outcome: &outcome,
    };
    let mut delivery = Delivery::default();
    let delivered = destination.deliver(&result, &mut delivery).await;
    (delivered, delivery)
}

fn delivery(remote_branch: Option<&str>, pull_request: Option<&str>) -> Delivery {
    Delivery {
        remote_branch: remote_branch.map(str::to_owned),
        pull_request: pull_request.map(str::to_owned),
        time_ms: 0,
    }
}

#[tokio::test]
async fn a_push_sends_only_the_result_branch() {
    let forge = Arc::new(FakeForge::default());

    let (delivered, confirmed) = deliver(&forge, false, HEAD).await;

    delivered.assert_value();
    assert_eq!(confirmed, delivery(Some(BRANCH), None));
    assert_eq!(forge.calls(), [format!("push {BRANCH} {HEAD}")]);
}

#[tokio::test]
async fn a_pull_request_follows_its_base_and_its_head() {
    for (base, base_push) in [(None, true), (Some(START), false)] {
        let forge = Arc::new(FakeForge {
            base,
            ..FakeForge::default()
        });

        let (delivered, confirmed) = deliver(&forge, true, HEAD).await;

        delivered.assert_value();
        assert_eq!(confirmed, delivery(Some(BRANCH), Some(LINK)));
        let mut expected = vec![format!("read {BASE}")];
        expected.extend(base_push.then(|| format!("push {BASE} {START}")));
        expected.extend([format!("push {BRANCH} {HEAD}"), "review".to_owned()]);
        assert_eq!(forge.calls(), expected);
        let opened = forge.opened.lock().assert_value();
        let review = opened.first().assert_value();
        assert!(review.draft);
        assert_eq!(review.title, "[Benchmark] fix sample-1");
        assert_eq!(review.target.target_branch, BASE);
        assert_eq!(review.target.base_revision, START);
        assert_eq!(review.head_branch, BRANCH);
        assert_eq!(review.head_revision, HEAD);
        assert_eq!((&review.source_issue, &review.issue_link), (&None, &None));
        for part in [
            "not meant to be merged",
            "`run-1`",
            START,
            "failed with `tests'failed`",
        ] {
            assert!(review.description.contains(part), "{}", review.description);
        }
    }
}

#[tokio::test]
async fn a_base_branch_at_another_commit_is_never_moved() {
    let forge = Arc::new(FakeForge {
        base: Some(OTHER),
        ..FakeForge::default()
    });

    let (delivered, confirmed) = deliver(&forge, true, HEAD).await;

    let problem = delivered.assert_error();
    for part in [BASE, OTHER, START, "rename the scenario", "git push"] {
        assert!(problem.contains(part), "{part}: {problem}");
    }
    assert_eq!(confirmed, delivery(None, None));
    assert_eq!(forge.calls(), [format!("read {BASE}")]);
}

#[tokio::test]
async fn a_result_without_changes_is_pushed_without_a_pull_request() {
    let forge = Arc::new(FakeForge::default());

    let (delivered, confirmed) = deliver(&forge, true, START).await;

    delivered.assert_value();
    assert_eq!(confirmed, delivery(Some(BRANCH), None));
    assert_eq!(forge.calls(), [format!("push {BRANCH} {START}")]);
}

#[tokio::test]
async fn a_refused_push_stops_the_delivery_and_tells_how_to_repeat_it() {
    for refused in [BASE, BRANCH] {
        let forge = Arc::new(FakeForge {
            refused_push: Some(refused),
            ..FakeForge::default()
        });

        let (delivered, confirmed) = deliver(&forge, true, HEAD).await;

        let problem = delivered.assert_error();
        let hint = format!("`git push https://forge.example/acme/widgets.git {BRANCH}`");
        for part in [refused, "push refused", &hint] {
            assert!(problem.contains(part), "{part}: {problem}");
        }
        assert!(!problem.contains(TOKEN), "{problem}");
        assert!(!problem.contains(EARLIER_TOKEN), "{problem}");
        assert_eq!(confirmed, delivery(None, None));
        assert!(forge.opened.lock().assert_value().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_forge_that_sees_the_head_late_is_asked_again() {
    let late = SourceDeliveryError::review_head_not_visible();
    let forge = Arc::new(FakeForge {
        reviews: Mutex::new(vec![late.clone(), late].into()),
        ..FakeForge::default()
    });

    let (delivered, confirmed) = deliver(&forge, true, HEAD).await;

    delivered.assert_value();
    assert_eq!(confirmed, delivery(Some(BRANCH), Some(LINK)));
    assert_eq!(forge.opened.lock().assert_value().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_failed_pull_request_keeps_the_pushed_branch() {
    let late = SourceDeliveryError::review_head_not_visible();
    let refused = SourceDeliveryError::identity("drafts are not available");
    for (errors, attempts, cause) in [
        (vec![refused], 1, "drafts are not available"),
        (vec![late; 9], REVIEW_ATTEMPTS, "not visible"),
    ] {
        let forge = Arc::new(FakeForge {
            reviews: Mutex::new(errors.into()),
            ..FakeForge::default()
        });

        let (delivered, confirmed) = deliver(&forge, true, HEAD).await;

        let problem = delivered.assert_error();
        for part in [BRANCH, BASE, cause] {
            assert!(problem.contains(part), "{part}: {problem}");
        }
        assert_eq!(confirmed, delivery(Some(BRANCH), None));
        assert_eq!(forge.opened.lock().assert_value().len(), attempts);
    }
}

#[tokio::test]
async fn a_login_that_is_gone_stops_the_delivery_before_the_first_call() {
    let forge = Arc::new(FakeForge::default());
    let state = tempfile::tempdir().assert_value();

    let (delivered, confirmed) = deliver_with(&forge, Some(login(state.path(), None)), HEAD).await;

    let problem = delivered.assert_error();
    let hint = format!("`git push https://forge.example/acme/widgets.git {BRANCH}`");
    for part in ["nothing was pushed", "FORGEJO_TOKEN", &hint] {
        assert!(problem.contains(part), "{part}: {problem}");
    }
    assert!(!problem.contains("controller"), "{problem}");
    assert_eq!(confirmed, delivery(None, None));
    assert_eq!(forge.calls(), Vec::<String>::new());
}

#[test]
fn unconfirmed_effects_are_stored_as_null() {
    let stored = serde_json::to_value(Delivery::default()).assert_value();
    let expected = json!({"remoteBranch": null, "pullRequest": null, "timeMs": 0});
    assert_eq!(stored, expected);
}
