//! What one harness invocation took and what the harness says it cost.

use std::time::Duration;

use serde_json::Value;
use tokio::time::Instant;

use crate::native_v2_contract::{InvocationMeasurement, TokenUsageDelta, whole_milliseconds};

const NANO_USD_PER_USD: f64 = 1e9;

/// Monotonic clock of one harness invocation, started before its process.
#[derive(Clone, Copy)]
pub(crate) struct InvocationClock(Instant);

impl InvocationClock {
    pub(crate) fn start() -> Self {
        Self(Instant::now())
    }

    /// `tool_time` is the time up to `ended` in which a tool call ran, or `None` when unknown.
    pub(crate) fn measure(
        self,
        ended: Instant,
        tool_time: Option<Duration>,
        cost_nano_usd: Option<u64>,
    ) -> InvocationMeasurement {
        let duration = ended.saturating_duration_since(self.0);
        InvocationMeasurement {
            duration_ms: whole_milliseconds(duration),
            tool_ms: tool_time.map(|time| whole_milliseconds(time.min(duration))),
            cost_nano_usd,
        }
    }
}

/// Sum of the costs a harness states for the model calls of one invocation. A single call without
/// a stated cost leaves the sum unknown.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum StatedCost {
    #[default]
    Unstated,
    Stated(u64),
    Unknown,
}

impl StatedCost {
    pub(crate) fn add(&mut self, nano_usd: Option<u64>) {
        let total = match *self {
            Self::Unstated => Some(0),
            Self::Stated(total) => Some(total),
            Self::Unknown => None,
        };
        *self = total
            .zip(nano_usd)
            .and_then(|(total, cost)| total.checked_add(cost))
            .map_or(Self::Unknown, Self::Stated);
    }

    pub(crate) fn total(self) -> Option<u64> {
        match self {
            Self::Stated(total) => Some(total),
            Self::Unstated | Self::Unknown => None,
        }
    }
}

/// A cost in US dollars as a harness wrote it, in billionths. Harnesses write zero for a model
/// without a known price, so zero beside used or unknown tokens states nothing.
pub(crate) fn stated_cost(usd: Option<&Value>, usage: Option<TokenUsageDelta>) -> Option<u64> {
    let usd = usd?.as_f64()?;
    if usd == 0.0 {
        return usage.filter(|usage| !used_tokens(usage)).map(|_| 0);
    }
    let nano_usd = (usd * NANO_USD_PER_USD).round();
    // Rejects NaN as well. `u64::MAX as f64` rounds up to 2^64, the first value out of range.
    (nano_usd >= 0.0 && nano_usd < u64::MAX as f64).then_some(nano_usd as u64)
}

fn used_tokens(usage: &TokenUsageDelta) -> bool {
    [
        Some(usage.input_tokens),
        Some(usage.output_tokens),
        usage.cache_read_input_tokens,
        usage.cache_creation_input_tokens,
    ]
    .into_iter()
    .flatten()
    .any(|count| count.get() > 0)
}

#[cfg(test)]
#[path = "measurement/tests.rs"]
mod tests;
