//! One measured run of a scenario, from early refusals to the stored sample.
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::{Duration, Instant};

use openengine_cluster_protocol::{
    RunForceParams, RunId, RunStatus, RunStatusParams, RunTitle, SourceForgeBaseUrl,
    SourceForgeProviderId, SourceRevisionId, TerminalResult, TokenUsage, UnixTimestampMillis,
};
use serde_json::json;

use super::checkout::{Checkout, ResultRequest};
use super::conditions::Conditions;
use super::delivery::{CollectedResult, Delivery, DeliveryLevel, Destination, DestinationRequest};
use super::host::Host;
use super::sample::{self, Measured, Outcome, Role, Sample, SampleFolder, SampledScenario, total_usage};
use super::scenario::{self, LoadError};
use super::{SCENARIO_FOLDER, git};
use crate::native_v2_cli::execution::{
    BenchmarkSubmission, CliExecutionContext, RunEnd, another_run, prepare_benchmark,
    wait_for_run_end,
};
use crate::native_v2_cli::support::{default_local_state_root, invalid};
use crate::native_v2_cli::{
    CliOutcome, CliRunStatus, DetachSignal, NamedRunSource, NativeV2CliBackend, NativeV2CliError,
    PreparedRunRequest, RunSourceForge,
};
use crate::native_v2_local::{
    benchmark_checkouts, capture_local_native_environment, check_lane_executables,
    local_resolved_source, validate_workspace_state,
};
use crate::native_v2_observability::history::breakdown::RunBreakdown;
use crate::v2_run_ledger::RunLedgerError;

/// Parent of all result branches: `zeroshot-bench/SCENARIO/SAMPLE-ID`.
pub(super) const BRANCH_ROOT: &str = "zeroshot-bench";
const STOP_ATTEMPTS: usize = 3;
const STOP_RETRY_DELAY: Duration = Duration::from_secs(2);
/// The reason that the engine records for a force-stopped run.
const FORCE_STOPPED: &str = "force_stopped";
const CONTROLLER_LOST: &str = "controller_lost";

#[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
pub struct BenchRunArgs {
    /// Name of the scenario in .zeroshot/benchmarks, as `bench list` shows it.
    #[arg(value_name = "SCENARIO", value_parser = scenario::parse_name)]
    pub scenario: String,
    /// Records the sample as part of this experiment. Without it the sample is a baseline.
    #[arg(long, value_name = "NAME", value_parser = parse_experiment)]
    pub experiment: Option<String>,
    /// Label to store with the sample. Repeat for several; each key may occur once.
    #[arg(long = "tag", value_name = "KEY=VALUE", value_parser = parse_tag)]
    pub tags: Vec<(String, String)>,
    /// First run the scenario once without measuring it, for example to fill caches.
    #[arg(long)]
    pub warmup: bool,
    /// Push the result branch to your remote after the measured run. The branch leaves this
    /// machine, with all history of the start commit that the remote does not have yet.
    #[arg(long)]
    pub push: bool,
    /// Push the result branch and open a draft pull request marked as a benchmark. Also pushes the
    /// start commit as zeroshot-bench/SCENARIO/base, the base branch of the pull request. Includes
    /// --push. Needs a supported forge and your login for it.
    #[arg(long)]
    pub allow_pr: bool,
    /// Forge provider ID for the Git remote, for example source.forgejo or source.gitlab. Only for
    /// --allow-pr, and only needed when the forge is not identified automatically, as with Forgejo.
    #[arg(
        long,
        value_name = "PROVIDER",
        value_parser = parse_provider,
        requires = "source_base_url",
        requires = "allow_pr"
    )]
    pub source_provider: Option<SourceForgeProviderId>,
    /// Public HTTPS base URL of the forge instance, including any installation path.
    #[arg(
        long,
        value_name = "URL",
        value_parser = parse_base_url,
        requires = "source_provider",
        requires = "allow_pr"
    )]
    pub source_base_url: Option<SourceForgeBaseUrl>,
}

fn parse_provider(value: &str) -> Result<SourceForgeProviderId, String> {
    SourceForgeProviderId::new(value).map_err(|error| error.to_string())
}

fn parse_base_url(value: &str) -> Result<SourceForgeBaseUrl, String> {
    SourceForgeBaseUrl::new(value).map_err(|error| error.to_string())
}

fn parse_experiment(value: &str) -> Result<String, String> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err("an experiment name is not empty and has no control characters".to_owned());
    }
    Ok(value.to_owned())
}

fn parse_tag(value: &str) -> Result<(String, String), String> {
    match value.split_once('=') {
        Some((key, value)) if !key.is_empty() => Ok((key.to_owned(), value.to_owned())),
        _ => Err("a tag has the form KEY=VALUE with a key that is not empty".to_owned()),
    }
}

impl BenchRunArgs {
    fn delivery_level(&self) -> DeliveryLevel {
        match (self.push, self.allow_pr) {
            (_, true) => DeliveryLevel::PullRequest,
            (true, false) => DeliveryLevel::Pushed,
            (false, false) => DeliveryLevel::Local,
        }
    }

    fn source_forge(&self) -> Option<RunSourceForge> {
        let provider = self.source_provider.clone()?;
        let base_url = self.source_base_url.clone()?;
        Some(RunSourceForge { provider, base_url })
    }

    fn unique_tags(&self) -> Result<BTreeMap<String, String>, NativeV2CliError> {
        let mut tags = BTreeMap::new();
        for (key, value) in &self.tags {
            if tags.insert(key.clone(), value.clone()).is_some() {
                return Err(invalid(&format!(
                    "--tag {key:?} is given more than once; use each key once"
                )));
            }
        }
        Ok(tags)
    }
}

/// The caller's interrupt signal. It arrives once and stays received.
struct Interrupt<'a> {
    signal: Option<Pin<Box<dyn Future<Output = ()> + Send + 'a>>>,
}

impl<'a> Interrupt<'a> {
    fn new(signal: &'a mut impl DetachSignal) -> Self {
        Self {
            signal: Some(signal.wait()),
        }
    }

    async fn wait(&mut self) {
        if let Some(signal) = &mut self.signal {
            signal.await;
            self.signal = None;
        }
    }

    /// Work that may be dropped at any point.
    async fn or<T>(
        &mut self,
        work: impl Future<Output = Result<T, NativeV2CliError>>,
    ) -> Result<T, NativeV2CliError> {
        tokio::select! {
            biased;
            () = self.wait() => Err(interrupted()),
            result = work => result,
        }
    }

    fn check(&self) -> Result<(), NativeV2CliError> {
        if self.received() {
            return Err(interrupted());
        }
        Ok(())
    }

    fn received(&self) -> bool {
        self.signal.is_none()
    }
}

fn interrupted() -> NativeV2CliError {
    NativeV2CliError::Local(
        "interrupted before the measured run was submitted; no sample was stored".to_owned(),
    )
}

/// Everything that is fixed before the first run starts.
struct Benchmark {
    root: PathBuf,
    state_root: PathBuf,
    checkouts: PathBuf,
    scenario: SampledScenario,
    request: PreparedRunRequest,
    /// Without the facts that only the controller of a run knows.
    planned: Conditions,
    /// Null when the result stays on this machine.
    destination: Option<Destination>,
}

/// Creates the large future in a frame of its own. In the dispatcher it would take native stack from
/// every other command.
pub(in crate::native_v2_cli) fn run<'a, B, S, W>(
    arguments: BenchRunArgs,
    context: &'a CliExecutionContext<'_, B>,
    signal: &'a mut S,
    output: &'a mut W,
) -> Pin<Box<dyn Future<Output = Result<CliOutcome, NativeV2CliError>> + 'a>>
where
    B: NativeV2CliBackend,
    S: DetachSignal,
    W: Write,
{
    Box::pin(run_benchmark(arguments, context, signal, output))
}

async fn run_benchmark<B, S, W>(
    arguments: BenchRunArgs,
    context: &CliExecutionContext<'_, B>,
    signal: &mut S,
    output: &mut W,
) -> Result<CliOutcome, NativeV2CliError>
where
    B: NativeV2CliBackend,
    S: DetachSignal,
    W: Write,
{
    let tags = arguments.unique_tags()?;
    let mut interrupt = Interrupt::new(signal);
    let benchmark = interrupt.or(prepare(&arguments, context)).await?;
    if arguments.warmup {
        eprintln!("zeroshot: warm-up run, not measured");
        benchmark.warm_up(context.backend, &mut interrupt).await?;
    }
    eprintln!("zeroshot: measured run");
    let run = benchmark.perform(context.backend, &mut interrupt).await?;
    let conditions = benchmark.conditions(context.backend, &run.run_id).await;
    let id = uuid::Uuid::now_v7().to_string();
    let run_time_ms = u64::try_from(run.wall_time.as_millis()).unwrap_or(u64::MAX);
    let measured = Measured::new(run.end.breakdown.clone(), run_time_ms);
    let sample = Sample {
        schema: sample::SCHEMA.to_owned(),
        id,
        scenario: benchmark.scenario.clone(),
        started_at: run.started_at,
        role: match arguments.experiment {
            Some(_) => Role::Experiment,
            None => Role::Baseline,
        },
        experiment: arguments.experiment,
        tags,
        fingerprint: Some(conditions.fingerprint()?),
        conditions: Some(conditions),
        host: Some(Host::describe(&benchmark.state_root)),
        outcome: run.end.outcome.clone(),
        wall_time_ms: run_time_ms,
        token_usage: run.end.token_usage.clone(),
        retries: measured.retries,
        loop_iterations: measured.loop_iterations,
        executions: measured.executions,
        attempt_retries: measured.attempt_retries,
        time: measured.time,
        cost: measured.cost,
        nodes: measured.nodes,
        run_id: run.run_id.clone(),
        branch: None,
        head_commit: None,
        delivery: Delivery::default(),
    };
    let measured = MeasuredRun { run, sample };
    benchmark.conclude(measured, &mut interrupt, output).await?;
    Ok(CliOutcome::Finished)
}

async fn prepare<B: NativeV2CliBackend>(
    arguments: &BenchRunArgs,
    context: &CliExecutionContext<'_, B>,
) -> Result<Benchmark, NativeV2CliError> {
    let name = &arguments.scenario;
    let directory = super::current_directory()?;
    let root = git::checkout_root(&directory).await?;
    let path = root.join(SCENARIO_FOLDER).join(format!("{name}.json"));
    if !path.exists() {
        return Err(invalid(&format!(
            "scenario {name} does not exist: there is no {}; `zeroshot bench list` shows the \
             scenarios of this checkout",
            path.display()
        )));
    }
    let scenario = scenario::load(&root, &path)
        .await
        .map_err(|error| match error {
            LoadError::Invalid(problem) => invalid(&format!("scenario {name}: {problem}")),
            LoadError::Command(error) => error,
        })?;
    refuse_blocking_branch(&root, name).await?;
    let state_root = default_local_state_root()?;
    let checkouts = benchmark_checkouts(&state_root).map_err(unusable)?;
    for folder in [&state_root, &checkouts] {
        validate_workspace_state(&root, folder).map_err(unusable)?;
    }
    let digest = scenario.digest()?;
    let submission = BenchmarkSubmission {
        title: RunTitle::new(format!("Benchmark {name}")).map_err(unusable)?,
        input: scenario.input.clone(),
        graph: scenario.graph(&root),
        runtime_plan: scenario.runtime_plan(&root),
        profile: scenario.profile()?,
    };
    let mut request = prepare_benchmark(submission, context).await?;
    let environment = capture_local_native_environment(&directory).map_err(unusable)?;
    check_lane_executables(&request.intent.runtime, &environment, &root).map_err(unusable)?;
    identify_source(&mut request, &root, &scenario.start_commit)?;
    let planned = Conditions::planned(&request.intent, arguments.delivery_level())?;
    let destination = Destination::prepare(DestinationRequest {
        level: arguments.delivery_level(),
        forge: arguments.source_forge(),
        root: &root,
        invoking_directory: &directory,
        state_root: &state_root,
        scenario: name,
        start: &scenario.start_commit,
        environment: &environment,
    })
    .await?;
    Ok(Benchmark {
        root,
        state_root,
        checkouts,
        scenario: SampledScenario {
            name: name.to_owned(),
            digest,
            start_commit: scenario.start_commit,
        },
        request,
        planned,
        destination,
    })
}

fn unusable(error: impl std::fmt::Display) -> NativeV2CliError {
    invalid(&error.to_string())
}

/// A branch of either name occupies the path that Git needs as a folder for the result branches.
async fn refuse_blocking_branch(root: &Path, name: &str) -> Result<(), NativeV2CliError> {
    let candidates = [BRANCH_ROOT.to_owned(), format!("{BRANCH_ROOT}/{name}")];
    match git::existing_branch(root, candidates).await? {
        None => Ok(()),
        Some(branch) => Err(invalid(&format!(
            "branch {branch} prevents result branches named {BRANCH_ROOT}/{name}/SAMPLE-ID; \
             rename it with `git branch -m {branch} NEW-NAME` and retry"
        ))),
    }
}

/// The run works in a checkout without a remote, but it is a run of the user's repository. The
/// source, or the checkout's path when a normal run has none, selects the same Active Memory.
fn identify_source(
    request: &mut PreparedRunRequest,
    root: &Path,
    start: &SourceRevisionId,
) -> Result<(), NativeV2CliError> {
    let (workspace, source) = local_resolved_source(root, Path::new("git")).map_err(unusable)?;
    match source {
        Some(mut resolved) => {
            resolved.revision = start.clone();
            request.source = Some(NamedRunSource {
                resolved,
                dirty: false,
            });
        }
        None => request.memory_identity = Some(workspace),
    }
    Ok(())
}

/// One run that was admitted and has ended, as far as that could be confirmed.
struct EndedRun {
    checkout: Checkout,
    run_id: RunId,
    started_at: UnixTimestampMillis,
    wall_time: Duration,
    end: End,
}

struct MeasuredRun {
    run: EndedRun,
    sample: Sample,
}

struct End {
    outcome: Outcome,
    token_usage: Option<TokenUsage>,
    /// `None` when it could not be read. The sample is stored all the same.
    breakdown: Option<RunBreakdown>,
    /// Nothing can write to the checkout any more.
    stopped: bool,
}

impl Benchmark {
    /// What a run really started with. Facts that its controller did not leave stay unknown.
    async fn conditions<B: NativeV2CliBackend>(&self, backend: &B, run_id: &RunId) -> Conditions {
        let observed = backend.local_run_conditions(run_id).await;
        self.planned
            .clone()
            .observed(observed.ok().flatten().unwrap_or_default())
    }

    /// The warm-up leaves no branch, patch or sample. Only an interrupt keeps the measured run
    /// from taking place.
    async fn warm_up<B: NativeV2CliBackend>(
        &self,
        backend: &B,
        interrupt: &mut Interrupt<'_>,
    ) -> Result<(), NativeV2CliError> {
        let run = self.perform(backend, interrupt).await;
        match &run {
            Ok(run) => {
                if let Outcome::Failed { reason } = &run.end.outcome {
                    eprintln!(
                        "zeroshot: warm-up run {} failed: {reason}",
                        run.run_id.as_str()
                    );
                }
                if run.end.stopped {
                    remove(&run.checkout);
                } else {
                    eprintln!(
                        "zeroshot: warm-up run {} may still be active; its checkout stays at {}",
                        run.run_id.as_str(),
                        run.checkout.path().display()
                    );
                }
            }
            Err(error) => eprintln!("zeroshot: warm-up run failed: {error}"),
        }
        interrupt.check()
    }

    /// Runs the scenario once in a checkout of its own. An error means that certainly no run was
    /// admitted, and then the checkout is gone. A run that may exist is followed like any other.
    async fn perform<B: NativeV2CliBackend>(
        &self,
        backend: &B,
        interrupt: &mut Interrupt<'_>,
    ) -> Result<EndedRun, NativeV2CliError> {
        let checkout = Checkout::reserve(&self.checkouts)?;
        let filled = checkout.fill(&self.root, &self.scenario.start_commit);
        if let Err(error) = interrupt.or(filled).await {
            remove(&checkout);
            return Err(error);
        }
        let submitted = self.submit(&checkout, backend, interrupt).await;
        let (run_id, started_at, clock) = match submitted {
            Ok(submitted) => submitted,
            Err(error) => {
                remove(&checkout);
                return Err(error);
            }
        };
        let observed = {
            let signal = interrupt.wait();
            tokio::pin!(signal);
            wait_for_run_end(backend, &run_id, signal).await
        };
        let mut wall_time = clock.elapsed();
        if observed == RunEnd::Interrupted {
            eprintln!("zeroshot: interrupted; stopping run {}", run_id.as_str());
        }
        let status = settle(backend, &run_id, observed).await;
        if observed == RunEnd::Interrupted {
            wall_time = clock.elapsed();
        }
        Ok(EndedRun {
            end: End::read(backend, &run_id, status).await,
            checkout,
            run_id,
            started_at,
            wall_time,
        })
    }

    /// An error means that certainly no run was admitted. When that is open after a failed
    /// submission, the run counts as admitted: it may be working in the checkout.
    async fn submit<B: NativeV2CliBackend>(
        &self,
        checkout: &Checkout,
        backend: &B,
        interrupt: &mut Interrupt<'_>,
    ) -> Result<(RunId, UnixTimestampMillis, Instant), NativeV2CliError> {
        let mut request = another_run(&self.request)?;
        request.cwd = Some(checkout.path().to_path_buf());
        let run_id = request.run_id.clone();
        // An interrupt from here on stops an admitted run, so the submission itself must finish:
        // dropping it could leave a run behind that nobody knows.
        interrupt.or(std::future::ready(Ok(()))).await?;
        let started_at = crate::native_v2_runner::current_timestamp();
        let clock = Instant::now();
        let submitted = backend.run_submit(None, request).await;
        let id = run_id.as_str();
        match submitted {
            Ok(receipt) => {
                let id = receipt.run_id.as_str();
                eprintln!("zeroshot: run {id} started; follow it with `zeroshot watch {id}`");
                Ok((receipt.run_id, started_at, clock))
            }
            Err(error) if is_absent(backend, &run_id).await => Err(error),
            Err(error) => {
                eprintln!(
                    "zeroshot: {error}; run {id} may have started all the same, so the benchmark \
                     waits for it; follow it with `zeroshot watch {id}`"
                );
                Ok((run_id, started_at, clock))
            }
        }
    }

    /// Collects the result, stores the sample, delivers the result and prints the sample. The sample
    /// is stored before the remote is contacted, so nothing that ends this command during the delivery
    /// loses it, and again with what was delivered. The checkout stays when the result could not be
    /// collected completely, or when the run may still write to it.
    async fn conclude(
        &self,
        measured: MeasuredRun,
        interrupt: &mut Interrupt<'_>,
        output: &mut impl Write,
    ) -> Result<(), NativeV2CliError> {
        let MeasuredRun { run, mut sample } = measured;
        let kept = |problem: String| {
            NativeV2CliError::Local(format!(
                "{problem}; the checkout with the files of run {} stays at {}",
                run.run_id.as_str(),
                run.checkout.path().display()
            ))
        };
        let folder = SampleFolder::create(&self.state_root, &sample.scenario.name, &sample.id)
            .map_err(|error| kept(error.to_string()))?;
        let collected = self.collect(&run, &sample, &folder.patch()).await;
        if let Ok((branch, head)) = &collected {
            sample.branch = Some(branch.clone());
            sample.head_commit = Some(head.clone());
        }
        folder
            .store(&sample)
            .map_err(|error| kept(error.to_string()))?;
        let mut delivered = Ok(());
        if let Ok((branch, head)) = &collected {
            remove(&run.checkout);
            let result = CollectedResult {
                sample: &sample.id,
                branch,
                head,
                run: &run.run_id,
                outcome: &sample.outcome,
            };
            delivered = self.deliver(&result, interrupt, &mut sample.delivery).await;
            if sample.delivery != Delivery::default() {
                sample.wall_time_ms = sample.wall_time_ms.saturating_add(sample.delivery.time_ms);
                folder.store(&sample).map_err(|error| {
                    delivery_not_stored(&sample, (&error, delivered.as_ref().err()))
                })?;
            }
        }
        serde_json::to_writer(
            &mut *output,
            &json!({ "path": folder.path(), "sample": sample }),
        )?;
        writeln!(output)?;
        output.flush()?;
        let (branch, _) = collected.map_err(|problem| {
            kept(format!(
                "stored sample {} without its result: {problem}",
                sample.id
            ))
        })?;
        delivered.map_err(|problem| {
            NativeV2CliError::Local(format!(
                "stored sample {} and its local branch {branch}, but the delivery is incomplete: \
                 {problem}",
                sample.id
            ))
        })
    }

    /// Answers with the new local branch and its commit.
    async fn collect(
        &self,
        run: &EndedRun,
        sample: &Sample,
        patch: &Path,
    ) -> Result<(String, SourceRevisionId), String> {
        let id = run.run_id.as_str();
        if !run.end.stopped {
            return Err(format!(
                "could not confirm that the run has stopped; stop it with `zeroshot force-stop {id}`"
            ));
        }
        let scenario = &sample.scenario.name;
        let branch = format!("{BRANCH_ROOT}/{scenario}/{}", sample.id);
        let message = format!(
            "Benchmark {scenario} sample {}\n\nFinal files of run {id}.",
            sample.id
        );
        let request = ResultRequest {
            repository: &self.root,
            start: &self.scenario.start_commit,
            branch: &branch,
            message: &message,
            patch,
        };
        match run.checkout.collect(request).await {
            Ok(head) => Ok((branch, head)),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Delivers the result as requested. `delivery` holds what was confirmed, also after an error.
    /// Someone who interrupted the run gets its sample at once, and that is no failure.
    async fn deliver(
        &self,
        result: &CollectedResult<'_>,
        interrupt: &mut Interrupt<'_>,
        delivery: &mut Delivery,
    ) -> Result<(), String> {
        let Some(destination) = &self.destination else {
            return Ok(());
        };
        let branch = result.branch;
        if interrupt.received() {
            eprintln!(
                "zeroshot: the run was interrupted, so its result stays on the local branch \
                 {branch}. {}",
                destination.push_hint(branch)
            );
            return Ok(());
        }
        eprintln!("zeroshot: delivering {branch} to {}", destination.remote());
        let clock = Instant::now();
        let delivered = tokio::select! {
            biased;
            () = interrupt.wait() => Err(destination.interrupted(branch)),
            delivered = destination.deliver(result, delivery) => delivered,
        };
        delivery.time_ms = u64::try_from(clock.elapsed().as_millis()).unwrap_or(u64::MAX);
        delivered
    }
}

/// The delivery is over, but the stored sample does not have it. This is the only place that tells
/// what it did.
fn delivery_not_stored(
    sample: &Sample,
    (error, problem): (&NativeV2CliError, Option<&String>),
) -> NativeV2CliError {
    let Delivery {
        remote_branch,
        pull_request,
        ..
    } = &sample.delivery;
    let mut text = format!(
        "{error}. The stored sample {} lacks its delivery. Its result is on the local branch {}; \
         confirmed as pushed: {}; confirmed pull request: {}",
        sample.id,
        sample.branch.as_deref().unwrap_or("none"),
        remote_branch.as_deref().unwrap_or("none"),
        pull_request.as_deref().unwrap_or("none"),
    );
    if let Some(problem) = problem {
        text.push_str(&format!(". The delivery is incomplete: {problem}"));
    }
    NativeV2CliError::Local(text)
}

fn remove(checkout: &Checkout) {
    if let Err(error) = checkout.remove() {
        eprintln!(
            "zeroshot: could not remove the checkout {}: {error}; delete this folder yourself",
            checkout.path().display()
        );
    }
}

/// Whether it is certain that a failed submission left no run behind. A status that cannot be read
/// proves nothing, and neither does a missing run while a controller may still admit it.
async fn is_absent<B: NativeV2CliBackend>(backend: &B, run_id: &RunId) -> bool {
    if !is_unrecorded(backend, run_id).await {
        return false;
    }
    match backend.local_run_released(run_id).await {
        // The controller may have admitted the run before it exited.
        Ok(true) => is_unrecorded(backend, run_id).await,
        Ok(false) => false,
        // The storage of the run is already removed.
        Err(error) => is_not_found(&error),
    }
}

async fn is_unrecorded<B: NativeV2CliBackend>(backend: &B, run_id: &RunId) -> bool {
    let status = RunStatusParams::new(run_id.clone());
    matches!(backend.run_status(None, status).await, Err(error) if is_not_found(&error))
}

fn is_not_found(error: &NativeV2CliError) -> bool {
    matches!(
        error,
        NativeV2CliError::RunNotFound { .. }
            | NativeV2CliError::Ledger(RunLedgerError::RunNotFound)
    )
}

/// How a run ended: its last known status, and why this command had to stop it, if that is known.
struct Settled {
    status: Option<RunStatus>,
    cause: Option<&'static str>,
}

impl Settled {
    /// The cause explains only a failure that stopping the run itself has recorded. A run that
    /// ended before the stop took effect keeps its own result.
    fn reason<'a>(&self, recorded: &'a str) -> &'a str {
        match (self.cause, recorded) {
            (Some(cause), FORCE_STOPPED) => cause,
            // Stopping a run without a controller first records that the controller is gone.
            (Some(CONTROLLER_LOST), "runtime_lost") => CONTROLLER_LOST,
            _ => recorded,
        }
    }
}

/// Brings the run to a durable end. A run that is suspended, abandoned by its controller or
/// interrupted never gets there by itself.
async fn settle<B: NativeV2CliBackend>(backend: &B, run_id: &RunId, observed: RunEnd) -> Settled {
    let status = last_status(backend, run_id, observed).await;
    let cause = match &status {
        Some(RunStatus::Finished { .. }) => {
            return Settled {
                status,
                cause: None,
            };
        }
        Some(RunStatus::Suspended { .. }) => Some("suspended"),
        _ if observed == RunEnd::ControllerLost => Some(CONTROLLER_LOST),
        _ => None,
    };
    Settled {
        status: force_stop(backend, run_id).await.or(status),
        cause,
    }
}

/// Reads the status again when that fails, and when it does not show an end that was observed.
async fn last_status<B: NativeV2CliBackend>(
    backend: &B,
    run_id: &RunId,
    observed: RunEnd,
) -> Option<RunStatus> {
    let mut last = None;
    for attempt in 1..=STOP_ATTEMPTS {
        if attempt > 1 {
            tokio::time::sleep(STOP_RETRY_DELAY).await;
        }
        let params = RunStatusParams::new(run_id.clone());
        let Ok(result) = backend.run_status(None, params).await else {
            continue;
        };
        last = target_status(result.status);
        let ended = matches!(
            last,
            Some(RunStatus::Finished { .. } | RunStatus::Suspended { .. })
        );
        if ended || observed != RunEnd::Recorded {
            break;
        }
    }
    last
}

async fn force_stop<B: NativeV2CliBackend>(backend: &B, run_id: &RunId) -> Option<RunStatus> {
    let mut problem = String::new();
    for attempt in 1..=STOP_ATTEMPTS {
        if attempt > 1 {
            tokio::time::sleep(STOP_RETRY_DELAY).await;
        }
        let params = RunForceParams::new(run_id.clone());
        match backend.run_force(None, params).await {
            Ok(result) => {
                let status = target_status(result.status);
                if matches!(status, Some(RunStatus::Finished { .. })) {
                    return status;
                }
                problem = "it has not finished yet".to_owned();
            }
            Err(error) => problem = error.to_string(),
        }
    }
    eprintln!(
        "zeroshot: could not stop run {}: {problem}",
        run_id.as_str()
    );
    None
}

fn target_status(status: CliRunStatus) -> Option<RunStatus> {
    match status {
        CliRunStatus::Target(status) => Some(status),
        _ => None,
    }
}

impl End {
    async fn read<B: NativeV2CliBackend>(backend: &B, run_id: &RunId, settled: Settled) -> Self {
        let Some(RunStatus::Finished {
            terminal_result,
            metadata,
        }) = &settled.status
        else {
            let token_usage = match settled.status {
                Some(RunStatus::Suspended { metadata, .. }) => metadata.token_usage,
                _ => None,
            };
            return Self {
                outcome: Outcome::Failed {
                    reason: settled.cause.unwrap_or("stop_unconfirmed").to_owned(),
                },
                token_usage,
                breakdown: None,
                stopped: false,
            };
        };
        let outcome = match terminal_result {
            TerminalResult::Failed { reason, .. } => Outcome::Failed {
                reason: settled.reason(reason.as_str()).to_owned(),
            },
            TerminalResult::Succeeded { .. } => Outcome::Succeeded {},
        };
        // The end is durable moments before the controller exits. The ledger is complete and the
        // files are final only then.
        let stopped = backend.local_run_released(run_id).await.unwrap_or(false);
        let breakdown = backend.local_run_breakdown(run_id).await.ok().flatten();
        Self {
            outcome,
            token_usage: total_usage(metadata.token_usage.clone(), breakdown.as_ref()),
            breakdown,
            stopped,
        }
    }
}

#[cfg(test)]
#[path = "run/tests.rs"]
mod tests;
