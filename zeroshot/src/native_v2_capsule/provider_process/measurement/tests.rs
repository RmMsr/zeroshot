use openengine_cluster_protocol::TokenCount;
use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::json;

use super::*;

fn usage(input: u64, output: u64) -> TokenUsageDelta {
    TokenUsageDelta {
        input_tokens: TokenCount::new(input).assert_value(),
        output_tokens: TokenCount::new(output).assert_value(),
        cache_read_input_tokens: None,
        cache_creation_input_tokens: None,
    }
}

#[test]
fn a_stated_cost_is_exact_in_billionths_of_a_dollar() {
    let used = Some(usage(10, 1));
    for (usd, nano_usd) in [
        (json!(0.0123456789), 12_345_679),
        (json!(0.1), 100_000_000),
        (json!(3), 3_000_000_000),
    ] {
        assert_eq!(stated_cost(Some(&usd), used), Some(nano_usd), "{usd}");
    }
    // Three tenths have no exact binary form, their sum here has.
    let mut cost = StatedCost::default();
    for _ in 0..3 {
        cost.add(stated_cost(Some(&json!(0.1)), used));
    }
    assert_eq!(cost.total(), Some(300_000_000));
}

#[test]
fn values_that_are_no_amount_are_unknown() {
    let used = Some(usage(10, 1));
    for invalid in [json!(-0.01), json!(1e300), json!("0.1"), json!(null)] {
        assert_eq!(stated_cost(Some(&invalid), used), None, "{invalid}");
    }
    assert_eq!(stated_cost(None, used), None);
}

#[test]
fn zero_is_a_cost_only_without_tokens() {
    let zero = json!(0);
    assert_eq!(stated_cost(Some(&zero), Some(usage(0, 0))), Some(0));
    assert_eq!(stated_cost(Some(&zero), Some(usage(0, 1))), None);
    let cached = TokenUsageDelta {
        cache_read_input_tokens: Some(TokenCount::new(5).assert_value()),
        ..usage(0, 0)
    };
    assert_eq!(stated_cost(Some(&zero), Some(cached)), None);
    assert_eq!(stated_cost(Some(&zero), None), None);
}

#[test]
fn one_call_without_a_cost_leaves_the_sum_unknown() {
    let mut cost = StatedCost::default();
    assert_eq!(cost.total(), None);
    cost.add(Some(5));
    cost.add(None);
    cost.add(Some(5));
    assert_eq!(cost.total(), None);

    let mut overflow = StatedCost::default();
    overflow.add(Some(u64::MAX));
    overflow.add(Some(1));
    assert_eq!(overflow.total(), None);
}

fn models(names: &[&str]) -> BTreeSet<ModelId> {
    let model = |name: &&str| ModelId::new(*name).assert_value();
    names.iter().map(model).collect()
}

#[test]
fn stated_models_are_distinct_and_known_before_the_first_response() {
    let mut stated = StatedModels::default();
    assert_eq!(stated.all(), Some(BTreeSet::new()));
    for model in ["opus-b", "opus-a", "opus-b"] {
        stated.add(Some(model));
    }
    assert_eq!(stated.all(), Some(models(&["opus-a", "opus-b"])));
}

#[test]
fn one_response_without_a_usable_model_leaves_all_of_them_unknown() {
    for unusable in [None, Some(""), Some("two\nlines")] {
        let mut stated = StatedModels::default();
        stated.add(Some("opus-a"));
        stated.add(unusable);
        stated.add(Some("opus-b"));
        assert_eq!(stated.all(), None, "{unusable:?}");
    }
}

#[test]
fn more_models_than_the_limit_are_unknown_instead_of_cut() {
    let mut stated = StatedModels::default();
    for number in 0..MAX_STATED_MODELS {
        stated.add(Some(&format!("model-{number}")));
    }
    stated.add(Some("model-0"));
    assert_eq!(stated.all().assert_value().len(), MAX_STATED_MODELS);
    stated.add(Some("one-more"));
    assert_eq!(stated.all(), None);
}

#[tokio::test(start_paused = true)]
async fn an_invocation_lasts_from_its_clock_to_its_end() {
    let clock = InvocationClock::start();
    tokio::time::advance(Duration::from_millis(1500)).await;
    let ended = Instant::now();
    let report = |tool_time| HarnessReport {
        tool_time,
        ..HarnessReport::default()
    };
    let models = Some(models(&["claude-opus-5-6"]));
    let measured = clock.measure(
        ended,
        HarnessReport {
            tool_time: Some(Duration::from_millis(400)),
            cost_nano_usd: Some(7),
            models: models.clone(),
        },
    );
    assert_eq!(
        measured,
        InvocationMeasurement {
            duration_ms: 1500,
            tool_ms: Some(400),
            cost_nano_usd: Some(7),
            models,
        }
    );
    let longer = clock.measure(ended, report(Some(Duration::from_secs(9))));
    assert_eq!(longer.tool_ms, Some(1500));
    assert_eq!(clock.measure(ended, report(None)).tool_ms, None);
}
