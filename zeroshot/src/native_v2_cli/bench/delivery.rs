//! Delivery of one collected result: a push of its branch and, on request, a draft pull request.
//! The graph of the run takes no part in it, and nothing leaves the machine unless it was asked for.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use openengine_cluster_protocol::{ResolvedSource, RunId, SourceRevisionId};
use serde::{Deserialize, Serialize};

use super::super::{NativeV2CliError, RunSourceForge};
use super::super::local::native_forge::{self, NativeContext};
use super::super::support::invalid;
use super::run::BRANCH_ROOT;
use super::sample::Outcome;
use crate::execution::platform::private_directory;
use crate::native_v2_delivery::command::redact;
use crate::native_v2_delivery::transport::{GitTransport, GitTransportConfig};
use crate::native_v2_local::{
    DeliveryRemoteError, checkout_delivery_remote, local_delivery_git, remote_source,
};
use crate::source_code_provider::adapters::contributed::forgejo::FORGEJO_PROVIDER_ID;
use crate::source_code_provider::adapters::core::network::ForgeNetwork;
use crate::source_code_provider::adapters::core::{
    SourceDeliveryFactoryRequest, delivery_authority, delivery_uses_github, source_remote,
};
use crate::source_code_provider::{
    DeliveryTarget, SourceCapability, SourceDeliveryAuthority, SourceDeliveryCredential,
    SourceDeliveryError, SourceDeliveryRead, SourcePushRequest, SourceReviewRequest,
};

/// Private files of Git and forge clients, below the state root.
const PRIVATE_FOLDER: &str = "benchmark-delivery";
const READ_DEADLINE: Duration = Duration::from_secs(60);
/// A forge may see a branch only some time after Git has confirmed its push.
const REVIEW_ATTEMPTS: usize = 5;
const REVIEW_RETRY_DELAY: Duration = Duration::from_secs(3);

/// How far the result of a measured run may go.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum DeliveryLevel {
    Local,
    Pushed,
    /// Includes the push.
    PullRequest,
}

/// What was really delivered. Only effects that Git or the forge confirmed are in here.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Delivery {
    pub(super) remote_branch: Option<String>,
    /// Web address of the pull request.
    pub(super) pull_request: Option<String>,
    /// Pushing and opening the pull request, without the checks before the run.
    pub(super) time_ms: u64,
}

pub(super) struct DestinationRequest<'a> {
    pub(super) level: DeliveryLevel,
    /// The user's choice. Without it the forge must be known by its host name or a login.
    pub(super) forge: Option<RunSourceForge>,
    pub(super) root: &'a Path,
    pub(super) state_root: &'a Path,
    pub(super) scenario: &'a str,
    pub(super) start: &'a SourceRevisionId,
    pub(super) environment: &'a BTreeMap<String, String>,
}

/// Where the result goes. It exists only after the remote has passed the checks before the run.
pub(super) struct Destination {
    authority: Arc<dyn SourceDeliveryAuthority>,
    /// Credential-free URL.
    remote: String,
    root: PathBuf,
    scenario: String,
    /// The base branch of all pull requests of this scenario, at its start commit.
    base: DeliveryTarget,
    pull_request: bool,
    /// Login of the forge API. A push alone needs only the user's own Git login.
    token: Option<String>,
    network: ForgeNetwork,
}

/// The collected result of a measured run.
pub(super) struct CollectedResult<'a> {
    pub(super) sample: &'a str,
    pub(super) branch: &'a str,
    pub(super) head: &'a SourceRevisionId,
    pub(super) run: &'a RunId,
    pub(super) outcome: &'a Outcome,
}

impl Destination {
    /// Refuses what is known to fail, before a long run and without writing to the remote. The
    /// repository named in the scenario file plays no part: a shared file must not decide where
    /// code is sent.
    pub(super) async fn prepare(
        request: DestinationRequest<'_>,
    ) -> Result<Option<Self>, NativeV2CliError> {
        let pull_request = match request.level {
            DeliveryLevel::Local => return Ok(None),
            DeliveryLevel::Pushed => false,
            DeliveryLevel::PullRequest => true,
        };
        let remote = checkout_delivery_remote(request.root).map_err(no_remote)?;
        let base = format!("{BRANCH_ROOT}/{}/base", request.scenario);
        let mut source = remote_source(remote, &base, request.start.clone()).map_err(unusable)?;
        let token = if pull_request {
            Some(forge_login(&mut source, &request).await?)
        } else {
            None
        };
        let setup = Setup::new(&source, &request, pull_request)?;
        let destination = Self {
            authority: setup.authority()?,
            remote: source_remote(&source),
            root: request.root.to_owned(),
            scenario: request.scenario.to_owned(),
            base: DeliveryTarget::new(source.repository.as_str(), base, request.start.as_str())
                .map_err(unusable)?,
            pull_request,
            token,
            network: ForgeNetwork::from_snapshot(request.environment),
        };
        destination.check(&setup).await?;
        Ok(Some(destination))
    }

    async fn check(&self, setup: &Setup<'_>) -> Result<(), NativeV2CliError> {
        if self.pull_request {
            self.authority
                .check_access(&self.base.repository, self.credential(), None)
                .await
                .map_err(|error| {
                    invalid(&format!(
                        "--allow-pr has no access to {} on its forge; check your forge login, or \
                         use `--push`, which needs none: {}",
                        self.base.repository,
                        self.explain(&error)
                    ))
                })?;
        }
        let remote = &self.remote;
        for branch in [
            BRANCH_ROOT.to_owned(),
            format!("{BRANCH_ROOT}/{}", self.scenario),
        ] {
            if self.remote_head(setup, &branch).await?.is_some() {
                return Err(invalid(&format!(
                    "branch {branch} on {remote} prevents result branches named \
                     {BRANCH_ROOT}/{}/SAMPLE-ID; rename or delete it there and retry",
                    self.scenario
                )));
            }
        }
        if self.pull_request {
            let base = self.remote_head(setup, &self.base.target_branch).await?;
            self.require_base(base.as_deref())
                .map_err(|problem| invalid(&problem))?;
        }
        Ok(())
    }

    async fn remote_head(
        &self,
        setup: &Setup<'_>,
        branch: &str,
    ) -> Result<Option<String>, NativeV2CliError> {
        let mut credential = self.credential();
        // The GitHub adapter pushes with this token as well.
        if let Some(token) = self.token.as_deref().filter(|_| setup.uses_github()) {
            credential = credential.with_github_git_token(token);
        }
        setup
            .transport()
            .read_ref(branch, credential)
            .await
            .map_err(|error| {
                invalid(&format!(
                    "could not read branch {branch} of {}; check the connection and your Git login \
                     for this remote: {}",
                    self.remote,
                    self.explain(&error)
                ))
            })
    }

    /// Older pull requests of the scenario build on the base branch, so it never moves.
    fn require_base(&self, observed: Option<&str>) -> Result<(), String> {
        let DeliveryTarget {
            target_branch,
            base_revision,
            ..
        } = &self.base;
        match observed {
            Some(other) if other != base_revision => Err(format!(
                "branch {target_branch} on {} is at {other}, but the scenario starts at \
                 {base_revision}; delete that remote branch if its pull requests are no longer \
                 needed, or rename the scenario",
                self.remote
            )),
            _ => Ok(()),
        }
    }

    /// Pushes the result and opens its pull request. `delivery` receives every confirmed effect at
    /// once, so it is right also when this fails or is dropped halfway. The error tells what to do.
    pub(super) async fn deliver(
        &self,
        result: &CollectedResult<'_>,
        delivery: &mut Delivery,
    ) -> Result<(), String> {
        let branch = result.branch;
        // Forges refuse a pull request without commits.
        let changed = result.head.as_str() != self.base.base_revision;
        if self.pull_request && changed {
            self.publish_base()
                .await
                .map_err(|problem| format!("{problem}. {}", self.push_hint(branch)))?;
        }
        self.push(branch, result.head.as_str())
            .await
            .map_err(|error| {
                format!(
                    "could not push {branch} to {}. {}. {}",
                    self.remote,
                    self.push_hint(branch),
                    self.explain(&error)
                )
            })?;
        delivery.remote_branch = Some(branch.to_owned());
        if !self.pull_request {
            return Ok(());
        }
        if !changed {
            eprintln!(
                "zeroshot: the run changed nothing, so {branch} was pushed without a pull request"
            );
            return Ok(());
        }
        let link = self.open_pull_request(result).await.map_err(|error| {
            format!(
                "pushed {branch} to {}, but could not confirm its pull request. Look for it on the \
                 forge, or open a draft from {branch} into {} yourself. {}",
                self.remote,
                self.base.target_branch,
                self.explain(&error)
            )
        })?;
        delivery.pull_request = Some(link);
        Ok(())
    }

    /// What to do after an interrupt, when the last effect may have happened without an answer.
    pub(super) fn interrupted(&self, branch: &str) -> String {
        format!(
            "interrupted during the delivery to {}, which may have received more than the sample \
             says. {}",
            self.remote,
            self.push_hint(branch)
        )
    }

    /// Credential-free URL.
    pub(super) fn remote(&self) -> &str {
        &self.remote
    }

    pub(super) fn push_hint(&self, branch: &str) -> String {
        format!("Push it yourself with `git push {} {branch}`", self.remote)
    }

    async fn publish_base(&self) -> Result<(), String> {
        let branch = &self.base.target_branch;
        let failed = |action: &str, error: &SourceDeliveryError| {
            format!(
                "could not {action} the base branch {branch} on {}: {}",
                self.remote,
                self.explain(error)
            )
        };
        let read = SourceDeliveryRead {
            include_terminal_reviews: false,
            target: &self.base,
            head_branch: branch,
            known_review: None,
            include_review: false,
        };
        let observed = self
            .authority
            .observe_delivery(read, self.credential())
            .await
            .map_err(|error| failed("read", &error))?
            .head_revision;
        self.require_base(observed.as_deref())?;
        if observed.is_none() {
            self.push(branch, &self.base.base_revision)
                .await
                .map_err(|error| failed("push", &error))?;
        }
        Ok(())
    }

    async fn push(&self, branch: &str, revision: &str) -> Result<(), SourceDeliveryError> {
        let request = SourcePushRequest {
            workspace: self.root.clone(),
            target: self.base.clone(),
            head_branch: branch.to_owned(),
            head_revision: revision.to_owned(),
        };
        self.authority
            .push_branch(&request, self.credential())
            .await
    }

    /// Opens the draft and answers with its link.
    async fn open_pull_request(
        &self,
        result: &CollectedResult<'_>,
    ) -> Result<String, SourceDeliveryError> {
        let request = SourceReviewRequest {
            known_review: None,
            include_terminal_reviews: false,
            target: self.base.clone(),
            head_branch: result.branch.to_owned(),
            head_revision: result.head.as_str().to_owned(),
            draft: true,
            title: format!("[Benchmark] {} {}", self.scenario, result.sample),
            description: self.description(result),
            source_issue: None,
            issue_link: None,
        };
        let mut attempt = 1;
        let review = loop {
            let opened = self
                .authority
                .open_or_update_review(&request, self.credential())
                .await;
            match opened {
                Err(error) if attempt < REVIEW_ATTEMPTS && may_pass_later(&error) => {
                    attempt += 1;
                    tokio::time::sleep(REVIEW_RETRY_DELAY).await;
                }
                opened => break opened?,
            }
        };
        self.authority
            .review_links(&review)?
            .map(|links| links.url)
            .ok_or_else(|| SourceDeliveryError::identity("the forge has no link for it"))
    }

    /// Leaves out the scenario's input: mentions and closing keywords in it would take effect.
    fn description(&self, result: &CollectedResult<'_>) -> String {
        let outcome = match result.outcome {
            Outcome::Succeeded {} => "succeeded".to_owned(),
            Outcome::Failed { reason } => format!("failed with `{}`", reason.replace('`', "'")),
        };
        format!(
            "Result of a Zeroshot benchmark. It is not meant to be merged.\n\n\
             - Scenario: `{}`\n- Run: `{}`\n- Start commit: `{}`\n- Outcome: {outcome}",
            self.scenario,
            result.run.as_str(),
            self.base.base_revision
        )
    }

    fn credential(&self) -> SourceDeliveryCredential<'_> {
        SourceDeliveryCredential::token(self.token.as_deref().unwrap_or(""))
    }

    fn explain(&self, error: &SourceDeliveryError) -> String {
        let text = self.network.redact(&error.to_string());
        redact(&text, self.token.as_slice())
    }
}

/// The errors after which normal delivery repeats the same call, too.
fn may_pass_later(error: &SourceDeliveryError) -> bool {
    error.retryable_operation() || error.retryable_review_sync()
}

fn no_remote(error: DeliveryRemoteError) -> NativeV2CliError {
    let problem = match error {
        DeliveryRemoteError::Upstream { remote } => format!(
            "--push and --allow-pr use {remote}, the upstream remote of the current branch, but it \
             has no HTTPS or SSH URL without credentials. Change its URL, or configure another \
             upstream"
        ),
        DeliveryRemoteError::UnknownUpstream => {
            "--push and --allow-pr use the upstream remote of the current branch, but the branch \
             names none of the remotes that `git remote` lists. Configure an upstream"
                .to_owned()
        }
        DeliveryRemoteError::NoSingleRemote => {
            "--push and --allow-pr found no remote to use; they need an HTTPS or SSH URL without \
             credentials, on the upstream remote of the current branch or on the only such remote. \
             Configure an upstream"
                .to_owned()
        }
    };
    invalid(&format!(
        "{problem} with `git branch --set-upstream-to=REMOTE/BRANCH` and retry"
    ))
}

fn unusable(error: impl std::fmt::Display) -> NativeV2CliError {
    invalid(&error.to_string())
}

/// Identifies the forge of `source` and answers with the user's login for its API.
async fn forge_login(
    source: &mut ResolvedSource,
    request: &DestinationRequest<'_>,
) -> Result<String, NativeV2CliError> {
    let context = NativeContext {
        environment: request.environment,
        directory: request.root,
    };
    let refused = |error: NativeV2CliError| {
        invalid(&format!(
            "--allow-pr needs a supported forge and your login for it: {error}. `--push` works with \
             any Git host"
        ))
    };
    match &request.forge {
        Some(selection) => {
            native_forge::select_source_forge(source, selection).map_err(refused)?;
        }
        None => native_forge::enrich_source(source, context)
            .await
            .map_err(|error| {
                invalid(&format!(
                    "--allow-pr could not identify the forge of your remote: {error}. Or select it \
                     with `--source-provider PROVIDER --source-base-url URL`; Forgejo always needs \
                     this, with the provider {FORGEJO_PROVIDER_ID}. `--push` works with any Git host"
                ))
            })?,
    }
    let forge = source
        .remote
        .as_ref()
        .and_then(|remote| remote.forge.as_ref())
        .ok_or_else(|| {
            refused(NativeV2CliError::Local(
                "the remote belongs to none".to_owned(),
            ))
        })?;
    native_forge::token_for(forge, context)
        .await
        .map_err(refused)
}

/// The trusted programs and folders behind [`Destination`].
struct Setup<'a> {
    source: &'a ResolvedSource,
    request: &'a DestinationRequest<'a>,
    capabilities: &'static [SourceCapability],
    git: PathBuf,
    private: PathBuf,
}

impl<'a> Setup<'a> {
    fn new(
        source: &'a ResolvedSource,
        request: &'a DestinationRequest<'a>,
        pull_request: bool,
    ) -> Result<Self, NativeV2CliError> {
        let private = request.state_root.join(PRIVATE_FOLDER);
        private_directory(&private).map_err(|error| {
            invalid(&format!(
                "could not create the private folder {}: {error}; check the folder's permissions \
                 and free space",
                private.display()
            ))
        })?;
        Ok(Self {
            source,
            request,
            capabilities: if pull_request {
                &[SourceCapability::Push, SourceCapability::PullRequest]
            } else {
                &[SourceCapability::Push]
            },
            git: local_delivery_git(request.environment, request.root).map_err(unusable)?,
            private,
        })
    }

    fn authority(&self) -> Result<Arc<dyn SourceDeliveryAuthority>, NativeV2CliError> {
        let request = SourceDeliveryFactoryRequest {
            source: self.source,
            workspace: self.request.root,
            git_program: &self.git,
            gh_program: Path::new("gh"),
            home_directory: &self.private,
            private_directory: &self.private,
            git_identity: None,
            local_environment: Some(self.request.environment.clone()),
            forge_network: BTreeMap::new(),
            required_capabilities: self.capabilities,
            named_refs_only: true,
            operator_diagnostics: None,
        };
        delivery_authority(request, None, None).map_err(unusable)
    }

    /// Reads refs like the authority's own transport, but from Git itself for every forge.
    fn transport(&self) -> GitTransport {
        let config = GitTransportConfig {
            git_program: self.git.clone(),
            workspace: self.request.root.to_owned(),
            home_directory: self.private.clone(),
            private_directory: self.private.clone(),
            identity: None,
            local_environment: Some(self.request.environment.clone()),
            deadline: READ_DEADLINE,
        };
        GitTransport::new(config, source_remote(self.source))
    }

    fn uses_github(&self) -> bool {
        delivery_uses_github(self.source, self.capabilities)
    }
}

#[cfg(test)]
#[path = "delivery/tests.rs"]
mod tests;
