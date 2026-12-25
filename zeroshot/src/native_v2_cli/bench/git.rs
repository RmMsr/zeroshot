//! Read-only Git calls for scenarios. Neither a call that could not run nor a lookup that failed
//! reads as a missing commit.
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use openengine_cluster_protocol::SourceRevisionId;

use super::super::NativeV2CliError;
use super::super::support::invalid;
use crate::native_v2_delivery::command::{
    GitCommandOutput, capture_sensitive_with_stdout_limit, remove_repository_environment,
};

const DEADLINE: Duration = Duration::from_secs(10);
/// Commit messages can exceed the bound that suits one-line Git answers.
const MAX_OUTPUT_BYTES: usize = 1024 * 1024;

/// Root of the checkout or linked worktree that contains `directory`.
pub(super) async fn checkout_root(directory: &Path) -> Result<PathBuf, NativeV2CliError> {
    let output = git(directory, &["rev-parse", "--show-toplevel"]).await?;
    let root = output.stdout().trim_end_matches(['\r', '\n']);
    if output.diagnostic().exit_status != Some(0) || root.is_empty() {
        return Err(invalid(&format!(
            "benchmark scenarios belong to a Git checkout, and {} is not in one{}; change to a \
             folder inside the checkout and retry",
            directory.display(),
            reported(&output)
        )));
    }
    if !output.stdout_valid_utf8() || output.stdout_truncated() {
        return Err(invalid(
            "the path of this checkout is not valid UTF-8; move the checkout to another path",
        ));
    }
    Ok(PathBuf::from(root))
}

pub(super) enum LookupError {
    /// Git ran but could not read this commit; the message says why and how to continue.
    Failed(String),
    /// Git itself could not run, which says nothing about the commit.
    Command(NativeV2CliError),
}

impl From<LookupError> for NativeV2CliError {
    fn from(error: LookupError) -> Self {
        match error {
            LookupError::Failed(problem) => invalid(&problem),
            LookupError::Command(error) => error,
        }
    }
}

/// Full hash of the one commit that `revision` names, or `None` when it names no commit.
pub(super) async fn resolve_commit(
    root: &Path,
    revision: &str,
) -> Result<Option<SourceRevisionId>, LookupError> {
    let commit = format!("{revision}^{{commit}}");
    let output = git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &commit,
        ],
    )
    .await
    .map_err(LookupError::Command)?;
    let diagnostic = output.diagnostic();
    match diagnostic.exit_status {
        Some(0) => Ok(SourceRevisionId::new(output.stdout().trim_end()).ok()),
        // With `--quiet` a name that does not resolve ends with status 1, or silently with 128
        // for a reflog entry that is too old. A failed lookup explains itself on stderr.
        Some(1) => Ok(None),
        Some(128) if diagnostic.stderr.trim().is_empty() => Ok(None),
        _ => Err(LookupError::Failed(format!(
            "Git could not look up commit {revision:?}{}; check the repository with `git fsck`",
            reported(&output)
        ))),
    }
}

/// Subject and body, independent of the user's log, signature and encoding configuration.
pub(super) async fn commit_message(
    root: &Path,
    commit: &SourceRevisionId,
) -> Result<String, NativeV2CliError> {
    let output = git(
        root,
        &[
            "show",
            "--no-patch",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "--encoding=UTF-8",
            "--format=%B",
            commit.as_str(),
        ],
    )
    .await?;
    let problem = if output.diagnostic().exit_status != Some(0) {
        format!("could not be read{}", reported(&output))
    } else if output.stdout_truncated() {
        format!("is larger than {MAX_OUTPUT_BYTES} bytes")
    } else if !output.stdout_valid_utf8() {
        "is not valid UTF-8".to_owned()
    } else if output.stdout().trim().is_empty() {
        "is empty".to_owned()
    } else {
        return Ok(output.stdout().trim_end_matches(['\r', '\n']).to_owned());
    };
    Err(invalid(&format!(
        "the message of commit {commit} {problem}; pass the run input with --input FILE"
    )))
}

fn reported(output: &GitCommandOutput) -> String {
    match output.diagnostic().stderr.trim() {
        "" => String::new(),
        message => format!(" (Git reported: {message})"),
    }
}

async fn git(directory: &Path, arguments: &[&str]) -> Result<GitCommandOutput, NativeV2CliError> {
    let mut command = tokio::process::Command::new("git");
    remove_repository_environment(command.as_std_mut());
    command
        .current_dir(directory)
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        // A partial clone would otherwise contact its remote for a commit it does not have.
        .env("GIT_NO_LAZY_FETCH", "1")
        // Replacement refs are local, so another clone could not repeat what they show.
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .stdin(Stdio::null());
    capture_sensitive_with_stdout_limit(&mut command, DEADLINE, &[], MAX_OUTPUT_BYTES)
        .await
        .map_err(|failure| {
            invalid(&format!(
                "could not run Git: {}; check that `git` is installed, on PATH and responding",
                failure.context
            ))
        })
}
