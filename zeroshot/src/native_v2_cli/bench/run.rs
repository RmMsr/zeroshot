//! One measured run of a scenario, from early refusals to the stored sample.
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Instant;

use openengine_cluster_protocol::{
    RunTitle, SourceForgeBaseUrl, SourceForgeProviderId, SourceRevisionId,
};
use serde_json::Value;

use super::checkout::{Checkout, ResultRequest};
use super::conditions::Conditions;
use super::delivery::{CollectedResult, Delivery, DeliveryLevel, Destination, DestinationRequest};
use super::git;
use super::grade::{not_stored, retry_hint, scenario_error};
use super::grader::{Configuration, GraderRequest, PreparedGrader, Subject};
use super::host::Host;
use super::local_run::{EndedRun, Interrupt, Preflight, PreflightRequest, Session, remove};
use super::place::Place;
use super::progress::{Progress, Stage};
use super::sample::{self, Measured, Outcome, Role, Sample, SampleFolder, SampledScenario};
use super::scenario::{self, Scenario};
use super::workflow::{Overrides, RuntimeOverride};
use crate::native_v2_cli::execution::{
    BenchmarkSubmission, BenchmarkWork, CliExecutionContext, prepare_benchmark,
};
use crate::native_v2_cli::support::invalid;
use crate::native_v2_cli::{
    CliOutcome, DetachSignal, NativeV2CliBackend, NativeV2CliError, PreparedRunRequest,
    ProfileReference, RunSourceForge, parser,
};

/// Parent of all result branches: `zeroshot-bench/SCENARIO/SAMPLE-ID`.
pub(super) const BRANCH_ROOT: &str = "zeroshot-bench";
const NO_SAMPLE: &str = "interrupted before the measured run was submitted; no sample was stored";
const NO_GRADING: &str = "interrupted before the grader started; no grading was stored";

#[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
pub struct BenchRunArgs {
    /// Name of the scenario in .zeroshot/benchmarks, as `bench list` shows it.
    #[arg(value_name = "SCENARIO", value_parser = scenario::parse_name)]
    pub scenario: String,
    /// Records the sample as part of this experiment. Without it the sample is a baseline. Required
    /// with --profile, --runtime-config and --uniform-runtime-config.
    #[arg(long, value_name = "NAME", value_parser = parse_experiment)]
    pub experiment: Option<String>,
    /// Label to store with the sample. Repeat for several; each key may occur once.
    #[arg(long = "tag", value_name = "KEY=VALUE", value_parser = parse_tag)]
    pub tags: Vec<(String, String)>,
    /// Use this saved local profile, as NAME or local:NAME, instead of the scenario's graph or
    /// profile. It runs with its saved runtime plan unless a runtime option is given. Needs
    /// --experiment.
    #[arg(long, value_name = "NAME", value_parser = parse_profile)]
    pub profile: Option<ProfileReference>,
    /// Use the exact runtime plan of this JSON file instead of the one in the scenario or the
    /// profile. The path is relative to the current folder and may lie outside the checkout. The
    /// plan names only the nodes of the graph as written: imported profiles keep their saved
    /// runtime, and --uniform-runtime-config reaches their agents. Needs --experiment.
    #[arg(long, value_name = "FILE", conflicts_with = "uniform_runtime_config")]
    pub runtime_config: Option<PathBuf>,
    /// Use the one agent configuration of this JSON file for every agent node. Other nodes keep
    /// their bindings, and agent nodes their session scope if the file states none. Settings of the
    /// whole run, such as workspaceCheckpoints, come from the file or its defaults. The file does not
    /// say which plan it changes, so it does not make an ambiguous --profile clear. Needs
    /// --experiment.
    #[arg(long, value_name = "FILE")]
    pub uniform_runtime_config: Option<PathBuf>,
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

fn parse_profile(value: &str) -> Result<ProfileReference, String> {
    parser::parse_profile_reference(value.to_owned()).map_err(|error| error.to_string())
}

fn parse_provider(value: &str) -> Result<SourceForgeProviderId, String> {
    SourceForgeProviderId::new(value).map_err(|error| error.to_string())
}

fn parse_base_url(value: &str) -> Result<SourceForgeBaseUrl, String> {
    SourceForgeBaseUrl::new(value).map_err(|error| error.to_string())
}

pub(super) fn parse_experiment(value: &str) -> Result<String, String> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err("an experiment name is not empty and has no control characters".to_owned());
    }
    Ok(value.to_owned())
}

pub(super) fn parse_tag(value: &str) -> Result<(String, String), String> {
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

    fn overrides(&self) -> Overrides {
        let exact = self.runtime_config.clone().map(RuntimeOverride::Exact);
        let uniform = self.uniform_runtime_config.clone();
        Overrides {
            profile: self.profile.clone(),
            runtime: exact.or(uniform.map(RuntimeOverride::Uniform)),
        }
    }

    /// Comparisons take a baseline sample for the normal behavior of the project, so a run of another
    /// workflow must not become one.
    fn refuse_overridden_baseline(&self) -> Result<(), NativeV2CliError> {
        if self.experiment.is_some() || !self.overrides().are_given() {
            return Ok(());
        }
        Err(invalid(
            "--profile, --runtime-config and --uniform-runtime-config need --experiment NAME; \
             without it, later comparisons would take the sample for the normal behavior of the \
             project. Add --experiment NAME, or change the scenario or your default profile if this \
             is the new normal workflow",
        ))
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

/// Everything that is fixed before the first run starts.
struct Benchmark {
    place: Place,
    scenario: SampledScenario,
    request: PreparedRunRequest,
    /// Without the facts that only the controller of a run knows.
    planned: Conditions,
    /// Null when the result stays on this machine.
    destination: Option<Destination>,
    /// Grades the result of the measured run.
    grader: Option<PreparedGrader>,
}

/// Creates the large future in a frame of its own. In the dispatcher it would take native stack from
/// every other command.
///
/// Writing to `output` must not wait for a reader, as with `QueuedOutput`: the same task follows and
/// times the runs and stops them on Ctrl-C. Only flushing may wait, which happens once at the end.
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
    let interrupt = Interrupt::new(signal, NO_SAMPLE);
    let mut session = Session::new(context.backend, interrupt, Progress::stream(output));
    let measured = measure(arguments, context, &mut session).await;
    session.progress.finish(measured)
}

async fn measure<B: NativeV2CliBackend>(
    arguments: BenchRunArgs,
    context: &CliExecutionContext<'_, B>,
    session: &mut Session<'_, B>,
) -> Result<CliOutcome, NativeV2CliError> {
    let tags = arguments.unique_tags()?;
    arguments.refuse_overridden_baseline()?;
    let benchmark = session.interrupt.or(prepare(&arguments, context)).await?;
    if arguments.warmup {
        benchmark.warm_up(session).await?;
    }
    let run = benchmark.perform(&Stage::Measured, session).await?;
    let conditions = session
        .conditions(&benchmark.planned, &run.run_id, run.end.breakdown.as_ref())
        .await;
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
        host: Some(Host::describe(&benchmark.place.state_root)),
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
        gradings: Vec::new(),
    };
    let measured = MeasuredRun { run, sample };
    benchmark.conclude(measured, session).await?;
    Ok(CliOutcome::Finished)
}

async fn prepare<B: NativeV2CliBackend>(
    arguments: &BenchRunArgs,
    context: &CliExecutionContext<'_, B>,
) -> Result<Benchmark, NativeV2CliError> {
    let name = &arguments.scenario;
    let place = Place::find().await?;
    let path = place.existing_scenario_file(name)?;
    let scenario = scenario::load(&place.root, &path)
        .await
        .map_err(|error| scenario_error(name, error))?;
    refuse_blocking_branch(&place.root, name).await?;
    let digest = scenario.digest()?;
    let workflow = arguments
        .overrides()
        .applied_to(scenario.workflow(&place.root)?)?;
    let submission = BenchmarkSubmission {
        title: RunTitle::new(format!("Benchmark {name}"))
            .map_err(|error| invalid(&error.to_string()))?,
        input: scenario.input.clone(),
        work: BenchmarkWork::Scenario(workflow),
    };
    let preflight = Preflight::pass(PreflightRequest {
        run: prepare_benchmark(submission, context).await?,
        place: &place,
        start: &scenario.start_commit,
        delivery: arguments.delivery_level(),
    })
    .await?;
    let grader = prepare_grader(&place, (name, &scenario), context).await?;
    let destination = Destination::prepare(DestinationRequest {
        level: arguments.delivery_level(),
        forge: arguments.source_forge(),
        root: &place.root,
        invoking_directory: &place.directory,
        state_root: &place.state_root,
        scenario: name,
        start: &scenario.start_commit,
        environment: &preflight.environment,
    })
    .await?;
    Ok(Benchmark {
        place,
        scenario: SampledScenario {
            name: name.to_owned(),
            digest,
            start_commit: scenario.start_commit,
        },
        request: preflight.run,
        planned: preflight.planned,
        destination,
        grader,
    })
}

/// A long benchmark must not end at a grader that could never have worked.
async fn prepare_grader<B: NativeV2CliBackend>(
    place: &Place,
    (name, scenario): (&str, &Scenario),
    context: &CliExecutionContext<'_, B>,
) -> Result<Option<PreparedGrader>, NativeV2CliError> {
    let Some(grader) = &scenario.grader else {
        return Ok(None);
    };
    let request = GraderRequest {
        place,
        scenario: name,
        start: &scenario.start_commit,
        input: scenario.input.clone(),
        configuration: Configuration::named(grader.clone(), &place.root),
        origin: &format!("the `grader` of scenario {name}"),
    };
    PreparedGrader::prepare(request, context).await.map(Some)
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

struct MeasuredRun {
    run: EndedRun,
    sample: Sample,
}

/// The grader gave no quality result.
struct Ungraded {
    /// The stored record, when the grader had started and its grading is in there.
    record: Option<Value>,
    problem: String,
}

impl From<NativeV2CliError> for Ungraded {
    fn from(error: NativeV2CliError) -> Self {
        Self {
            record: None,
            problem: error.to_string(),
        }
    }
}

impl Benchmark {
    /// Runs the scenario once in a checkout of its own. An error means that certainly no run was
    /// admitted, and then the checkout is gone. The stage starts when the checkout is ready, so a
    /// repository that cannot give one is refused without any event.
    async fn perform<B: NativeV2CliBackend>(
        &self,
        stage: &Stage<'_>,
        session: &mut Session<'_, B>,
    ) -> Result<EndedRun, NativeV2CliError> {
        let checkout = Checkout::reserve(&self.place.checkouts)?;
        let filled = checkout.fill(&self.place.root, &self.scenario.start_commit);
        if let Err(error) = session.interrupt.or(filled).await {
            remove(&checkout);
            return Err(error);
        }
        session.progress.started(stage);
        session.perform(&self.request, checkout).await
    }

    /// The warm-up leaves no branch, patch or sample. Only an interrupt keeps the measured run
    /// from taking place.
    async fn warm_up<B: NativeV2CliBackend>(
        &self,
        session: &mut Session<'_, B>,
    ) -> Result<(), NativeV2CliError> {
        let run = self.perform(&Stage::Warmup, session).await;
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
        session.interrupt.check()
    }

    /// Collects the result, stores the sample, delivers the result, grades it and prints the sample.
    /// Once the sample is stored it is printed too, whatever fails after that. The sample is stored before the remote is contacted and before the grader starts, so nothing
    /// that ends this command from then on loses it, and again with what was delivered. The checkout
    /// stays when the result could not be collected completely, or when the run may still write to it.
    async fn conclude<B: NativeV2CliBackend>(
        &self,
        measured: MeasuredRun,
        session: &mut Session<'_, B>,
    ) -> Result<(), NativeV2CliError> {
        let MeasuredRun { run, mut sample } = measured;
        let kept = |problem: String| {
            NativeV2CliError::Local(format!(
                "{problem}; the checkout with the files of run {} stays at {}",
                run.run_id.as_str(),
                run.checkout.path().display()
            ))
        };
        let scenario = &sample.scenario.name;
        let folder = SampleFolder::create(&self.place.state_root, scenario, &sample.id)
            .map_err(|error| kept(error.to_string()))?;
        let collected = self.collect(&run, &sample, &folder.patch()).await;
        if let Ok((branch, head)) = &collected {
            sample.branch = Some(branch.clone());
            sample.head_commit = Some(head.clone());
        }
        let mut record = folder
            .store(&mut sample)
            .map_err(|error| kept(error.to_string()))?;
        let mut problems = Vec::new();
        if let Ok((branch, head)) = &collected {
            remove(&run.checkout);
            let result = CollectedResult {
                sample: &sample.id,
                branch,
                head,
                run: &run.run_id,
                outcome: &sample.outcome,
            };
            let delivered = self.deliver(&result, session, &mut sample.delivery).await;
            if sample.delivery != Delivery::default() {
                sample.wall_time_ms = sample.wall_time_ms.saturating_add(sample.delivery.time_ms);
                match folder.store(&mut sample) {
                    Ok(stored) => record = stored,
                    Err(error) => {
                        let stored = folder.read().map_or(record, |(stored, _)| stored);
                        session.progress.sample(folder.path(), &stored);
                        let problem = delivered.as_ref().err();
                        return Err(delivery_not_stored(&sample, (&error, problem)));
                    }
                }
            }
            if let Err(problem) = delivered {
                problems.push(format!("the delivery is incomplete: {problem}"));
            }
            match self.grade((&folder, &sample), session).await {
                Ok(graded) => record = graded.unwrap_or(record),
                Err(Ungraded {
                    record: graded,
                    problem,
                }) => {
                    record = graded.unwrap_or(record);
                    problems.push(format!(
                        "it has no quality result: {problem}; {}",
                        retry_hint(&sample.id, "")
                    ));
                }
            }
        }
        session.progress.sample(folder.path(), &record);
        let (branch, _) = collected.map_err(|problem| {
            kept(format!(
                "stored sample {} without its result: {problem}",
                sample.id
            ))
        })?;
        if problems.is_empty() {
            return Ok(());
        }
        Err(NativeV2CliError::Local(format!(
            "stored sample {} and its local branch {branch}, but {}",
            sample.id,
            problems.join("; and ")
        )))
    }

    /// Grades the stored result and answers with the record that holds the grading. `None` leaves the
    /// sample as it is: there is no grader, or someone who interrupted the command wants no more work.
    async fn grade<B: NativeV2CliBackend>(
        &self,
        (folder, sample): (&SampleFolder, &Sample),
        session: &mut Session<'_, B>,
    ) -> Result<Option<Value>, Ungraded> {
        let Some(grader) = &self.grader else {
            return Ok(None);
        };
        let id = &sample.id;
        if session.interrupt.received() {
            eprintln!(
                "zeroshot: interrupted, so sample {id} was not graded; grade it with `zeroshot \
                 bench grade {id}`"
            );
            return Ok(None);
        }
        session.interrupt.now_prevents(NO_GRADING);
        let subject = Subject {
            place: &self.place,
            sample: id,
            start: &self.scenario.start_commit,
            patch: &folder.patch(),
            head: sample.head_commit.as_ref(),
        };
        let grading = grader.grade(&subject, session).await?;
        let record = folder
            .append(&grading)
            .map_err(|error| not_stored(&grading, &error))?;
        match grading.result.problem() {
            None => Ok(Some(record)),
            Some(problem) => Err(Ungraded {
                record: Some(record),
                problem: problem.to_owned(),
            }),
        }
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
            repository: &self.place.root,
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
    async fn deliver<B: NativeV2CliBackend>(
        &self,
        result: &CollectedResult<'_>,
        session: &mut Session<'_, B>,
        delivery: &mut Delivery,
    ) -> Result<(), String> {
        let Some(destination) = &self.destination else {
            return Ok(());
        };
        let branch = result.branch;
        if session.interrupt.received() {
            eprintln!(
                "zeroshot: the run was interrupted, so its result stays on the local branch \
                 {branch}. {}",
                destination.push_hint(branch)
            );
            return Ok(());
        }
        session.progress.started(&Stage::Delivery {
            sample_id: result.sample,
            branch,
            remote: destination.remote(),
        });
        let clock = Instant::now();
        let delivered = tokio::select! {
            biased;
            () = session.interrupt.wait() => Err(destination.interrupted(branch)),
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

#[cfg(test)]
#[path = "run/tests.rs"]
mod tests;
