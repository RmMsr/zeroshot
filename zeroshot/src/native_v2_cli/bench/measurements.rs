//! What is compared between samples, and how: single values, range, median and difference.
use openengine_cluster_protocol::{TokenCount, TokenUsage};
use serde::{Serialize, Serializer};

use super::sample::{RunTime, Sample};

/// With fewer samples than this on a side, a comparison is shown with a warning.
pub(super) const FEW: usize = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Unit {
    Milliseconds,
    Tokens,
    Usd,
    Count,
}

/// An exact number. Whole numbers are written without a fraction, as in the sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Amount(pub(super) f64);

/// Up to here every whole number is exact, in JavaScript too.
const MAX_EXACT: f64 = 9_007_199_254_740_991.0;

impl Serialize for Amount {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.fract() == 0.0 && self.0.abs() <= MAX_EXACT {
            serializer.serialize_i64(self.0 as i64)
        } else {
            serializer.serialize_f64(self.0)
        }
    }
}

/// One known value of one sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Reading {
    pub(super) value: f64,
    /// Only the known part of a larger value.
    pub(super) incomplete: bool,
}

impl Reading {
    pub(super) fn complete(value: f64) -> Self {
        Self {
            value,
            incomplete: false,
        }
    }
}

pub(super) struct Measurement {
    /// The path of its field in the sample.
    pub(super) name: &'static str,
    pub(super) unit: Unit,
    /// `None` is unknown, which is never zero.
    pub(super) read: fn(&Sample) -> Option<Reading>,
}

const fn measurement(
    name: &'static str,
    unit: Unit,
    read: fn(&Sample) -> Option<Reading>,
) -> Measurement {
    Measurement { name, unit, read }
}

/// Nothing about a grader is in here.
pub(super) const MEASUREMENTS: [Measurement; 16] = [
    measurement("wallTimeMs", Unit::Milliseconds, |sample| {
        whole(Some(sample.wall_time_ms))
    }),
    measurement("delivery.timeMs", Unit::Milliseconds, |sample| {
        whole(Some(sample.delivery.time_ms))
    }),
    measurement("time.totalMs", Unit::Milliseconds, |sample| {
        time(sample, |time| time.total_ms)
    }),
    measurement("time.agentMs", Unit::Milliseconds, |sample| {
        time(sample, |time| time.agent_ms)
    }),
    measurement("time.toolMs", Unit::Milliseconds, |sample| {
        time(sample, |time| time.tool_ms)
    }),
    measurement("time.waitingMs", Unit::Milliseconds, |sample| {
        time(sample, |time| time.waiting_ms)
    }),
    measurement("time.outsideNodesMs", Unit::Milliseconds, |sample| {
        time(sample, |time| time.outside_nodes_ms)
    }),
    measurement("tokenUsage.inputTokens", Unit::Tokens, |sample| {
        tokens(sample, |usage| Some(usage.input_tokens))
    }),
    measurement("tokenUsage.outputTokens", Unit::Tokens, |sample| {
        tokens(sample, |usage| Some(usage.output_tokens))
    }),
    measurement("tokenUsage.cacheReadInputTokens", Unit::Tokens, |sample| {
        tokens(sample, |usage| usage.cache_read_input_tokens)
    }),
    measurement(
        "tokenUsage.cacheCreationInputTokens",
        Unit::Tokens,
        |sample| tokens(sample, |usage| usage.cache_creation_input_tokens),
    ),
    measurement("cost.usd", Unit::Usd, |sample| {
        sample.cost.map(|cost| Reading {
            value: cost.usd,
            incomplete: !cost.complete,
        })
    }),
    measurement("retries", Unit::Count, |sample| whole(sample.retries)),
    measurement("loopIterations", Unit::Count, |sample| {
        whole(sample.loop_iterations)
    }),
    measurement("executions", Unit::Count, |sample| whole(sample.executions)),
    measurement("attemptRetries", Unit::Count, |sample| {
        whole(sample.attempt_retries)
    }),
];

fn whole(value: Option<u64>) -> Option<Reading> {
    value.map(|value| Reading::complete(value as f64))
}

fn time(sample: &Sample, part: fn(&RunTime) -> Option<u64>) -> Option<Reading> {
    whole(sample.time.as_ref().and_then(part))
}

fn tokens(sample: &Sample, part: fn(&TokenUsage) -> Option<TokenCount>) -> Option<Reading> {
    let usage = sample.token_usage.as_ref()?;
    Some(Reading {
        value: part(usage)?.get() as f64,
        incomplete: !usage.complete,
    })
}

/// The two sides of a comparison.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Sides<T> {
    pub(super) baseline: T,
    pub(super) compared: T,
}

impl<T> Sides<T> {
    pub(super) fn map<U>(&self, convert: impl Fn(&T) -> U) -> Sides<U> {
        Sides {
            baseline: convert(&self.baseline),
            compared: convert(&self.compared),
        }
    }

    /// Both sides with their names in messages.
    pub(super) fn named(&self) -> [(&'static str, &T); 2] {
        [
            ("the baseline", &self.baseline),
            ("the compared side", &self.compared),
        ]
    }

    /// Both sides with their names in tables.
    pub(super) fn rows(&self) -> [(&'static str, &T); 2] {
        [("baseline", &self.baseline), ("compared", &self.compared)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct Range {
    pub(super) minimum: Amount,
    pub(super) maximum: Amount,
}

/// One measurement on one side.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Statistics {
    /// One for each sample, in their order. Null is unknown and left out of everything else.
    pub(super) values: Vec<Option<Amount>>,
    /// Which of `values` are only the known part.
    pub(super) incomplete_values: Vec<bool>,
    pub(super) known: usize,
    pub(super) range: Option<Range>,
    pub(super) median: Option<Amount>,
    /// Whether range and median use a value that is incomplete.
    pub(super) incomplete: bool,
}

impl Statistics {
    pub(super) fn of(readings: &[Option<Reading>]) -> Self {
        let mut known: Vec<f64> = readings
            .iter()
            .flatten()
            .map(|reading| reading.value)
            .collect();
        known.sort_by(f64::total_cmp);
        let incomplete_values: Vec<_> = readings
            .iter()
            .map(|reading| reading.is_some_and(|reading| reading.incomplete))
            .collect();
        Self {
            values: readings
                .iter()
                .map(|reading| reading.map(|reading| Amount(reading.value)))
                .collect(),
            known: known.len(),
            range: known
                .first()
                .zip(known.last())
                .map(|(minimum, maximum)| Range {
                    minimum: Amount(*minimum),
                    maximum: Amount(*maximum),
                }),
            median: median(&known).map(Amount),
            incomplete: incomplete_values.contains(&true),
            incomplete_values,
        }
    }
}

/// `sorted` is in ascending order.
fn median(sorted: &[f64]) -> Option<f64> {
    let upper = *sorted.get(sorted.len() / 2)?;
    if sorted.len() % 2 == 1 {
        return Some(upper);
    }
    let lower = sorted[sorted.len() / 2 - 1];
    Some(lower + (upper - lower) / 2.0)
}

/// The compared side minus the baseline.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Difference {
    pub(super) absolute: Option<Amount>,
    /// Null when the median of the baseline is 0.
    pub(super) relative_percent: Option<Amount>,
    pub(super) incomplete: bool,
}

/// One measurement on both sides, with the difference between their medians.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Contrast {
    #[serde(flatten)]
    pub(super) sides: Sides<Statistics>,
    pub(super) difference: Difference,
}

impl Contrast {
    pub(super) fn of(readings: &Sides<Vec<Option<Reading>>>) -> Self {
        let sides = readings.map(|readings| Statistics::of(readings));
        let medians = sides.baseline.median.zip(sides.compared.median);
        let absolute = medians.map(|(baseline, compared)| compared.0 - baseline.0);
        let relative = medians
            .filter(|(baseline, _)| baseline.0 != 0.0)
            .zip(absolute)
            .map(|((baseline, _), absolute)| absolute / baseline.0 * 100.0);
        let difference = Difference {
            absolute: absolute.map(Amount),
            relative_percent: relative.map(Amount),
            incomplete: absolute.is_some()
                && (sides.baseline.incomplete || sides.compared.incomplete),
        };
        Self { sides, difference }
    }

    pub(super) fn is_unknown(&self) -> bool {
        self.sides.baseline.known == 0 && self.sides.compared.known == 0
    }
}

pub(super) fn few_samples(side: &str, samples: usize) -> Option<String> {
    (samples < FEW).then(|| {
        let samples = super::text::count(samples, "sample");
        format!("{side} has only {samples}; with fewer than {FEW}, a difference can be chance")
    })
}

#[cfg(test)]
#[path = "measurements/tests.rs"]
mod tests;
