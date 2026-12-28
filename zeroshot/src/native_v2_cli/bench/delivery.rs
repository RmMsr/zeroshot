//! Delivery of one collected result: a push of its branch and, on request, a draft pull request.
//! The graph of the run takes no part in it, and nothing leaves the machine unless it was asked for.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use openengine_cluster_protocol::{ResolvedSource, RunId, SourceForgeIdentity, SourceRevisionId};
use serde::{Deserialize, Serialize};

use super::super::{NativeV2CliError, RunSourceForge};
use super::super::local::native_forge::{self, LocalLogins, NativeContext};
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
    SourceDeliveryFactoryRequest, delivery_authority, delivery_uses_github, source_forge,
    source_remote,
};
use crate::source_code_provider::{
    DeliveryTarget, SourceCapability, SourceDeliveryAuthority, SourceDeliveryCredential,
    SourceDeliveryError, SourceDeliveryRead, SourcePushRequest, SourceReviewRequest,
};

/// Private files of Git and forge clients, below the state root.
const PRIVATE_FOLDER: &str = "benchmark-delivery";
const CHECK_DEADLINE: Duration = Duration::from_secs(60);
/// Takes the place of a sample ID in the check for write access, which never creates the branch.
const WRITE_CHECK: &str = "write-check";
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
    pub(super) invoking_directory: &'a Path,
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
    /// Only for a pull request. A push alone needs only the user's own Git login.
    login: Option<ForgeLogin>,
    network: ForgeNetwork,
}

/// Login of the forge API. A token can expire during the runs, so this is what it takes to read it
/// again.
struct ForgeLogin {
    forge: SourceForgeIdentity,
    environment: BTreeMap<String, String>,
    invoking_directory: PathBuf,
    workspace: PathBuf,
    state_root: PathBuf,
    /// The token that passed the checks before the runs.
    checked: String,
}

impl ForgeLogin {
    async fn read(&self) -> Result<String, NativeV2CliError> {
        let logins = LocalLogins {
            environment: &self.environment,
            invoking_directory: &self.invoking_directory,
            workspace: &self.workspace,
            state_root: &self.state_root,
        };
        native_forge::review_token_for(&self.forge, logins).await
    }
}

/// The destination together with the login that is valid now.
struct Access<'a> {
    destination: &'a Destination,
    token: Option<String>,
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
        let login = if pull_request {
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
            login,
            network: ForgeNetwork::from_snapshot(request.environment),
        };
        let token = destination
            .login
            .as_ref()
            .map(|login| login.checked.clone());
        destination.access(token).check(&setup).await?;
        Ok(Some(destination))
    }

    fn access(&self, token: Option<String>) -> Access<'_> {
        Access {
            destination: self,
            token,
        }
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
        let token = match &self.login {
            Some(login) => Some(login.read().await.map_err(|error| {
                format!(
                    "nothing was pushed, because your forge login could not be read again: {}. {}",
                    reason(error),
                    self.push_hint(branch)
                )
            })?),
            None => None,
        };
        let access = self.access(token);
        let pull_request = self.login.is_some();
        // Forges refuse a pull request without commits.
        let changed = result.head.as_str() != self.base.base_revision;
        if pull_request && changed {
            access
                .publish_base()
                .await
                .map_err(|problem| format!("{problem}. {}", self.push_hint(branch)))?;
        }
        access
            .push(branch, result.head.as_str())
            .await
            .map_err(|error| {
                format!(
                    "could not push {branch} to {}. {}. {}",
                    self.remote,
                    self.push_hint(branch),
                    access.explain(&error)
                )
            })?;
        delivery.remote_branch = Some(branch.to_owned());
        if !pull_request {
            return Ok(());
        }
        if !changed {
            eprintln!(
                "zeroshot: the run changed nothing, so {branch} was pushed without a pull request"
            );
            return Ok(());
        }
        let link = access.open_pull_request(result).await.map_err(|error| {
            format!(
                "pushed {branch} to {}, but could not confirm its pull request. Look for it on the \
                 forge, or open a draft from {branch} into {} yourself. {}",
                self.remote,
                self.base.target_branch,
                access.explain(&error)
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
}

impl Access<'_> {
    async fn check(&self, setup: &Setup<'_>) -> Result<(), NativeV2CliError> {
        let Destination {
            authority,
            remote,
            scenario,
            base,
            login,
            ..
        } = self.destination;
        if login.is_some() {
            authority
                .check_access(&base.repository, self.credential(), None)
                .await
                .map_err(|error| {
                    invalid(&format!(
                        "--allow-pr has no access to {} on its forge; check your forge login, or \
                         use `--push`, which needs none: {}",
                        base.repository,
                        self.explain(&error)
                    ))
                })?;
        }
        for branch in [BRANCH_ROOT.to_owned(), format!("{BRANCH_ROOT}/{scenario}")] {
            if self.remote_head(setup, &branch).await?.is_some() {
                return Err(invalid(&format!(
                    "branch {branch} on {remote} prevents result branches named \
                     {BRANCH_ROOT}/{scenario}/SAMPLE-ID; rename or delete it there and retry"
                )));
            }
        }
        if login.is_some() {
            let observed = self.remote_head(setup, &base.target_branch).await?;
            self.destination
                .require_base(observed.as_deref())
                .map_err(|problem| invalid(&problem))?;
        }
        let branch = format!("{BRANCH_ROOT}/{scenario}/{WRITE_CHECK}");
        setup
            .transport()
            .check_push(&branch, &base.base_revision, self.git_credential(setup))
            .await
            .map_err(|error| {
                invalid(&format!(
                    "{remote} can be read but not pushed to; check your Git login for this remote \
                     and its permission to push: {}",
                    self.explain(&error)
                ))
            })
    }

    async fn remote_head(
        &self,
        setup: &Setup<'_>,
        branch: &str,
    ) -> Result<Option<String>, NativeV2CliError> {
        setup
            .transport()
            .read_ref(branch, self.git_credential(setup))
            .await
            .map_err(|error| {
                invalid(&format!(
                    "could not read branch {branch} of {}; check the connection and your Git login \
                     for this remote: {}",
                    self.destination.remote,
                    self.explain(&error)
                ))
            })
    }

    /// The GitHub adapter pushes with the token of the API as well.
    fn git_credential(&self, setup: &Setup<'_>) -> SourceDeliveryCredential<'_> {
        let credential = self.credential();
        match self.token.as_deref().filter(|_| setup.uses_github()) {
            Some(token) => credential.with_github_git_token(token),
            None => credential,
        }
    }

    async fn publish_base(&self) -> Result<(), String> {
        let destination = self.destination;
        let branch = &destination.base.target_branch;
        let failed = |action: &str, error: &SourceDeliveryError| {
            format!(
                "could not {action} the base branch {branch} on {}: {}",
                destination.remote,
                self.explain(error)
            )
        };
        let read = SourceDeliveryRead {
            include_terminal_reviews: false,
            target: &destination.base,
            head_branch: branch,
            known_review: None,
            include_review: false,
        };
        let observed = destination
            .authority
            .observe_delivery(read, self.credential())
            .await
            .map_err(|error| failed("read", &error))?
            .head_revision;
        destination.require_base(observed.as_deref())?;
        if observed.is_none() {
            self.push(branch, &destination.base.base_revision)
                .await
                .map_err(|error| failed("push", &error))?;
        }
        Ok(())
    }

    async fn push(&self, branch: &str, revision: &str) -> Result<(), SourceDeliveryError> {
        let request = SourcePushRequest {
            workspace: self.destination.root.clone(),
            target: self.destination.base.clone(),
            head_branch: branch.to_owned(),
            head_revision: revision.to_owned(),
        };
        self.destination
            .authority
            .push_branch(&request, self.credential())
            .await
    }

    /// Opens the draft and answers with its link.
    async fn open_pull_request(
        &self,
        result: &CollectedResult<'_>,
    ) -> Result<String, SourceDeliveryError> {
        let destination = self.destination;
        let request = SourceReviewRequest {
            known_review: None,
            include_terminal_reviews: false,
            target: destination.base.clone(),
            head_branch: result.branch.to_owned(),
            head_revision: result.head.as_str().to_owned(),
            draft: true,
            title: format!("[Benchmark] {} {}", destination.scenario, result.sample),
            description: destination.description(result),
            source_issue: None,
            issue_link: None,
        };
        let mut attempt = 1;
        let review = loop {
            let opened = destination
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
        destination
            .authority
            .review_links(&review)?
            .map(|links| links.url)
            .ok_or_else(|| SourceDeliveryError::identity("the forge has no link for it"))
    }

    fn credential(&self) -> SourceDeliveryCredential<'_> {
        SourceDeliveryCredential::token(self.token.as_deref().unwrap_or(""))
    }

    fn explain(&self, error: &SourceDeliveryError) -> String {
        let Destination { login, network, .. } = self.destination;
        let checked = login.as_ref().map(|login| login.checked.clone());
        let tokens: Vec<_> = self.token.iter().cloned().chain(checked).collect();
        redact(&network.redact(&error.to_string()), &tokens)
    }
}

/// The errors after which normal delivery repeats the same call, too.
fn may_pass_later(error: &SourceDeliveryError) -> bool {
    error.retryable_operation() || error.retryable_review_sync()
}

fn no_remote(error: DeliveryRemoteError) -> NativeV2CliError {
    let problem = match error {
        DeliveryRemoteError::Unreadable => {
            "Git could not tell which remote the current branch is pushed to. Check that \
             `git status` and `git remote --verbose` work, and that the branch has a UTF-8 name"
                .to_owned()
        }
        DeliveryRemoteError::UnknownRemote { setting } => format!(
            "the Git setting {setting} names none of the remotes that `git remote` lists. {}",
            select_with(&setting)
        ),
        DeliveryRemoteError::Unusable { remote, setting } => {
            let (origin, alternative) = match setting {
                Some(setting) => (
                    format!("which the Git setting {setting} selects"),
                    format!(" {}", select_with(&setting)),
                ),
                None => ("the only remote".to_owned(), String::new()),
            };
            format!(
                "remote {remote}, {origin}, needs exactly one push URL, an HTTPS or SSH URL without \
                 credentials. `git remote get-url --push --all {remote}` shows what it has, and \
                 `git remote set-url --push {remote} URL` changes it.{alternative}"
            )
        }
        DeliveryRemoteError::NoRemote => {
            "this repository has no remote. Add one with `git remote add NAME URL`".to_owned()
        }
        DeliveryRemoteError::SeveralRemotes { detached: false } => {
            "the current branch names no remote, and there are several. Select one with \
             `git branch --set-upstream-to=REMOTE/BRANCH` or `git config remote.pushDefault REMOTE`"
                .to_owned()
        }
        DeliveryRemoteError::SeveralRemotes { detached: true } => {
            "HEAD is detached, and there are several remotes. Check out a branch that has an \
             upstream, or select a remote with `git config remote.pushDefault REMOTE`"
                .to_owned()
        }
    };
    invalid(&format!(
        "--push and --allow-pr push where `git push` sends the current branch, but {problem}"
    ))
}

/// How to select another remote where `setting` decides.
fn select_with(setting: &str) -> String {
    if setting.ends_with(".remote") {
        "Select another remote with `git branch --set-upstream-to=REMOTE/BRANCH`".to_owned()
    } else {
        format!("Select another remote with `git config {setting} REMOTE`")
    }
}

/// The text of a problem, without the name of a local controller that takes no part here.
pub(super) fn reason(error: NativeV2CliError) -> String {
    match error {
        NativeV2CliError::Local(problem) => problem,
        error => error.to_string(),
    }
}

fn unusable(error: impl std::fmt::Display) -> NativeV2CliError {
    invalid(&error.to_string())
}

/// Identifies the forge of `source` and reads the user's login for its API.
async fn forge_login(
    source: &mut ResolvedSource,
    request: &DestinationRequest<'_>,
) -> Result<ForgeLogin, NativeV2CliError> {
    let refused = |error: NativeV2CliError| {
        invalid(&format!(
            "--allow-pr needs a supported forge and your login for it: {}. `--push` works with any \
             Git host",
            reason(error)
        ))
    };
    match &request.forge {
        Some(selection) => {
            native_forge::select_source_forge(source, selection).map_err(refused)?;
        }
        None => {
            let context = NativeContext {
                environment: request.environment,
                directory: request.root,
            };
            native_forge::enrich_source(source, context)
                .await
                .map_err(|error| {
                    invalid(&format!(
                        "--allow-pr could not identify the forge of your remote: {}. Or select it \
                         with `--source-provider PROVIDER --source-base-url URL`; Forgejo always \
                         needs this, with the provider {FORGEJO_PROVIDER_ID}. `--push` works with \
                         any Git host",
                        reason(error)
                    ))
                })?;
        }
    }
    let mut login = ForgeLogin {
        forge: source_forge(source).expect("both branches above store the forge or fail"),
        environment: request.environment.clone(),
        invoking_directory: request.invoking_directory.to_owned(),
        workspace: request.root.to_owned(),
        state_root: request.state_root.to_owned(),
        checked: String::new(),
    };
    login.checked = login.read().await.map_err(refused)?;
    Ok(login)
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

    /// Reads refs and checks a push like the authority's own transport, but with Git itself for
    /// every forge.
    fn transport(&self) -> GitTransport {
        let config = GitTransportConfig {
            git_program: self.git.clone(),
            workspace: self.request.root.to_owned(),
            home_directory: self.private.clone(),
            private_directory: self.private.clone(),
            identity: None,
            local_environment: Some(self.request.environment.clone()),
            deadline: CHECK_DEADLINE,
        };
        GitTransport::new(config, source_remote(self.source)).with_named_refs_only(true)
    }

    fn uses_github(&self) -> bool {
        delivery_uses_github(self.source, self.capabilities)
    }
}

#[cfg(test)]
#[path = "delivery/tests.rs"]
mod tests;
