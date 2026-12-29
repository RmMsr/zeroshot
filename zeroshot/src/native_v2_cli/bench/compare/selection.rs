//! Which samples are compared, or why there is nothing to compare.
use std::collections::BTreeSet;

use openengine_cluster_protocol::Sha256Digest;

use crate::native_v2_cli::bench::measurements::Sides;
use crate::native_v2_cli::bench::sample::{Role, StoredSample};
use crate::native_v2_cli::bench::text::{count, quoted, shell_argument, time};

const MILLIS_PER_DAY: u64 = 24 * 60 * 60 * 1_000;

pub(super) struct Request<'a> {
    pub(super) scenario: &'a str,
    /// The task that the scenario file has now. Samples of any other one take no part.
    pub(super) digest: Sha256Digest,
    /// `None` compares the newest baseline sample.
    pub(super) experiment: Option<&'a str>,
    pub(super) window_days: u64,
    /// Milliseconds since 1970.
    pub(super) now: u64,
}

impl Request<'_> {
    fn in_window(&self, stored: &StoredSample) -> bool {
        let length = self.window_days.saturating_mul(MILLIS_PER_DAY);
        stored.sample.started_at.get() >= self.now.saturating_sub(length)
    }

    /// The smallest window that certainly holds `stored` also a moment from now.
    fn window_for(&self, stored: &StoredSample) -> u64 {
        self.now.saturating_sub(stored.sample.started_at.get()) / MILLIS_PER_DAY + 1
    }

    fn days(&self) -> String {
        match self.window_days {
            1 => "the last day".to_owned(),
            days => format!("the last {days} days"),
        }
    }

    fn renewal(&self) -> String {
        format!("`zeroshot bench run {}`", self.scenario)
    }
}

/// `samples` are sorted by time and stay so. Neither side of the answer is empty.
pub(super) fn select(
    request: &Request<'_>,
    samples: Vec<StoredSample>,
) -> Result<Sides<Vec<StoredSample>>, String> {
    let experiment = request
        .experiment
        .map(|name| experiment(request, (name, &samples)))
        .transpose()?;
    let is_task = |stored: &StoredSample| stored.sample.scenario.digest == request.digest;
    let (task, others): (Vec<_>, Vec<_>) = samples
        .into_iter()
        .filter(|stored| stored.sample.role == Role::Baseline)
        .partition(is_task);
    let (mut baseline, older): (Vec<_>, Vec<_>) = task
        .into_iter()
        .partition(|stored| request.in_window(stored));
    let Some(newest) = baseline.pop() else {
        return Err(stale(request, (&older, others.len())));
    };
    if let Some(compared) = experiment {
        baseline.push(newest);
        return Ok(Sides { baseline, compared });
    }
    if baseline.is_empty() {
        return Err(no_earlier_baseline(request, (&newest, &older)));
    }
    Ok(Sides {
        baseline,
        compared: vec![newest],
    })
}

/// All samples of an experiment, whatever their age.
fn experiment(
    request: &Request<'_>,
    (name, samples): (&str, &[StoredSample]),
) -> Result<Vec<StoredSample>, String> {
    let experiments: Vec<_> = samples
        .iter()
        .filter(|stored| stored.sample.role == Role::Experiment)
        .collect();
    let named = |stored: &&&StoredSample| stored.sample.experiment.as_deref() == Some(name);
    let compared: Vec<_> = experiments
        .iter()
        .filter(named)
        .filter(|stored| stored.sample.scenario.digest == request.digest)
        .map(|stored| (*stored).clone())
        .collect();
    if !compared.is_empty() {
        return Ok(compared);
    }
    let scenario = request.scenario;
    let mut problem = match experiments.iter().filter(named).count() {
        0 => format!(
            "experiment {} has no sample of scenario {scenario}",
            quoted(name)
        ),
        number => format!(
            "experiment {} has only {} of an earlier version of the task of scenario {scenario}, \
             which cannot be compared with the current one",
            quoted(name),
            count(number, "sample")
        ),
    };
    let names: BTreeSet<_> = experiments
        .iter()
        .filter_map(|stored| stored.sample.experiment.as_deref())
        .map(quoted)
        .collect();
    if names.is_empty() {
        problem.push_str("; the scenario has no experiments yet");
    } else {
        let names: Vec<_> = names.into_iter().collect();
        problem.push_str(&format!(
            "; the experiments of the scenario are {}",
            names.join(", ")
        ));
    }
    Err(format!(
        "{problem}; measure this one with `zeroshot bench run {scenario} --experiment {}`",
        shell_argument(name)
    ))
}

/// `older` are baseline samples of the task before the window, `others` the number of those that
/// solved another task.
fn stale(request: &Request<'_>, (older, others): (&[StoredSample], usize)) -> String {
    let scenario = request.scenario;
    let problem = format!(
        "the baseline of scenario {scenario} is stale: no baseline sample of its task is from {}",
        request.days()
    );
    let Some(newest) = older.last() else {
        let reason = if others == 0 {
            String::new()
        } else {
            format!(
                "; {} solved another task, because the scenario has changed or belongs to another \
                 repository",
                count(others, "stored baseline sample")
            )
        };
        return format!(
            "{problem}, and there is no older one{reason}. Measure a baseline with {}",
            request.renewal()
        );
    };
    let problem = format!(
        "{problem}. The newest one is from {}",
        time(newest.sample.started_at)
    );
    // Drift needs two samples.
    let wanted = if request.experiment.is_some() { 1 } else { 2 };
    match wider_window(request, (older, wanted)) {
        Some(days) => format!(
            "{problem}. Renew the baseline with {}, or include older samples with `--window {days}`",
            request.renewal()
        ),
        None => format!(
            "{problem}. It is the only older one, and drift needs two baseline samples. Measure new \
             ones with {}",
            request.renewal()
        ),
    }
}

fn no_earlier_baseline(
    request: &Request<'_>,
    (newest, older): (&StoredSample, &[StoredSample]),
) -> String {
    let problem = format!(
        "scenario {} has only one baseline sample from {}, of {}, so there is no earlier baseline to \
         compare it with. Measure another one with {}",
        request.scenario,
        request.days(),
        time(newest.sample.started_at),
        request.renewal()
    );
    match wider_window(request, (older, 1)) {
        Some(days) => format!("{problem}, or include older samples with `--window {days}`"),
        None => format!("{problem}; there is no older sample of this task"),
    }
}

/// The window that holds the newest `wanted` (at least one) of the older samples. `None` when there
/// are fewer, because a longer window would then be refused as well.
fn wider_window(request: &Request<'_>, (older, wanted): (&[StoredSample], usize)) -> Option<u64> {
    let oldest = older.iter().rev().nth(wanted.checked_sub(1)?)?;
    Some(request.window_for(oldest))
}
