//! The isolated checkout of one run, and the collection of its result.
//!
//! The checkout of a benchmark run holds the start commit and its history and nothing else of the
//! user's repository. That of a grader also holds the stored result as one commit on top.
//! In that repository only [`Checkout::collect`] writes: new objects and one new branch.
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use openengine_cluster_protocol::SourceRevisionId;
use tokio::process::Command;

use super::super::NativeV2CliError;
use super::super::support::invalid;
use super::git;
use crate::native_v2_delivery::command::{GitCommandOutput, delivery_identity};
use crate::native_v2_supervisor::checkpoints::filesystem::remove_disposable_tree;

#[path = "checkout/lfs.rs"]
mod lfs;
#[path = "checkout/repositories.rs"]
mod repositories;

/// Copying and committing a large repository takes far longer than a lookup.
const DEADLINE: Duration = Duration::from_secs(30 * 60);
/// Says nothing about the benchmark or the commit it replays.
const NEUTRAL_BRANCH: &str = "main";
const RESULT_MESSAGE: &str = "Change the project as requested.";
const COLLECTED_INDEX: &str = "zeroshot-collected-index";

pub(super) struct Checkout {
    path: PathBuf,
}

/// Where the result of a run goes.
pub(super) struct ResultRequest<'a> {
    pub(super) repository: &'a Path,
    pub(super) start: &'a SourceRevisionId,
    pub(super) branch: &'a str,
    pub(super) message: &'a str,
    pub(super) patch: &'a Path,
}

/// The result of an earlier run, as it is stored.
pub(super) struct StoredResult<'a> {
    pub(super) repository: &'a Path,
    pub(super) start: &'a SourceRevisionId,
    pub(super) patch: &'a Path,
    /// The commit on the result branch. The user may have deleted it.
    pub(super) head: Option<&'a SourceRevisionId>,
}

impl Checkout {
    /// Creates the empty private folder. The caller removes it, also when [`Self::fill`] fails.
    pub(super) fn reserve(parent: &Path) -> Result<Self, NativeV2CliError> {
        let path = parent.join(uuid::Uuid::now_v7().to_string());
        crate::execution::platform::private_directory(parent)
            .and_then(|()| crate::execution::platform::private_directory(&path))
            .and_then(|()| std::fs::canonicalize(&path))
            .map(|path| Self { path })
            .map_err(|error| {
                invalid(&format!(
                    "could not create a checkout below {}: {error}; check the folder's \
                     permissions and free space",
                    parent.display()
                ))
            })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn remove(&self) -> std::io::Result<()> {
        remove_disposable_tree(&self.path)
    }

    /// Checks out `start` from the repository at `root`. Fetching one hash transfers only what is
    /// reachable from it. A worktree or a clone would also give access to later commits.
    pub(super) async fn fill(
        &self,
        root: &Path,
        start: &SourceRevisionId,
    ) -> Result<(), NativeV2CliError> {
        self.copy_history(root, start).await?;
        self.check_out(start).await
    }

    /// Checks out what the patch makes of the start commit, as one commit on it. Without a change
    /// that is the start commit itself. Answers with the commit. The caller removes the folder, also
    /// after an error.
    pub(super) async fn fill_result(
        &self,
        result: &StoredResult<'_>,
    ) -> Result<SourceRevisionId, NativeV2CliError> {
        self.copy_history(result.repository, result.start).await?;
        let replayed = self.commit_patch(result.start, result.patch).await?;
        self.require_same_files(result, &replayed).await?;
        self.check_out(&replayed).await?;
        Ok(replayed)
    }

    /// Git applies a damaged patch without an error when it still finds a place for every part. The
    /// commits themselves differ in their dates and messages.
    async fn require_same_files(
        &self,
        result: &StoredResult<'_>,
        replayed: &SourceRevisionId,
    ) -> Result<(), NativeV2CliError> {
        let Some(head) = result.head else {
            return Ok(());
        };
        let repository = result.repository;
        if git::resolve_commit(repository, head.as_str())
            .await?
            .is_none()
        {
            return Ok(());
        }
        if tree(repository, head).await? == tree(&self.path, replayed).await? {
            return Ok(());
        }
        Err(invalid(&format!(
            "the stored result {} does not give the files of commit {head}, which holds the result \
             of the run; restore the original `result.patch`, or run the scenario again",
            result.patch.display()
        )))
    }

    /// Applies the patch only to an index of its own, so neither line ending rules nor filters can
    /// change what was recorded.
    async fn commit_patch(
        &self,
        start: &SourceRevisionId,
        patch: &Path,
    ) -> Result<SourceRevisionId, NativeV2CliError> {
        let changes = std::fs::metadata(patch).map_err(|error| {
            invalid(&format!(
                "could not read the stored result {}: {error}",
                patch.display()
            ))
        })?;
        // Git refuses to apply a patch without content.
        if changes.len() == 0 {
            return Ok(start.clone());
        }
        let mut read = self.collecting();
        read.args(["read-tree", start.as_str()]);
        run(read, "read the start commit").await?;
        let mut apply = self.collecting();
        apply
            .args(["-c", "apply.ignoreWhitespace=no"])
            .args(["apply", "--cached", "--binary", "--whitespace=nowarn"])
            .arg(patch);
        run(apply, "apply the stored result to the start commit").await?;
        let tree = self.write_tree().await?;
        // Only a leftover from here on, and nothing that a grader should see.
        let _ = std::fs::remove_file(self.collected_index());
        self.commit_tree(&tree, start, RESULT_MESSAGE).await
    }

    async fn copy_history(
        &self,
        root: &Path,
        start: &SourceRevisionId,
    ) -> Result<(), NativeV2CliError> {
        let format = line(root, &["rev-parse", "--show-object-format"]).await?;
        let mut init = git::command(&self.path);
        init.args(["init", "--quiet", "--template="])
            .arg(format!("--object-format={format}"))
            .arg(format!("--initial-branch={NEUTRAL_BRANCH}"));
        run(init, "create the checkout").await?;
        self.copy_exclude_file(root).await?;

        let mut fetch = transfer(&self.path);
        // A shallow repository passes its boundary on, or the history would look damaged.
        fetch.arg("--update-shallow").arg(root).arg(start.as_str());
        run(fetch, "copy the start commit into the checkout")
            .await
            .map_err(|error| {
                invalid(&format!(
                    "{error}. If this repository is a partial clone, objects of the start commit \
                     may be missing; fetch them with `git fetch --refetch --no-filter` and retry"
                ))
            })
    }

    /// The first checkout of an empty folder.
    async fn check_out(&self, commit: &SourceRevisionId) -> Result<(), NativeV2CliError> {
        let mut checkout = git::command(&self.path);
        checkout
            // The objects of Git LFS are not here, so its filter would fail instead of leaving
            // the pointer files.
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .args(["-c", "core.fsmonitor=false"])
            .args(["checkout", "--quiet", "--no-recurse-submodules"])
            .args(["-B", NEUTRAL_BRANCH, commit.as_str(), "--"]);
        run(checkout, "check out the files").await
    }

    /// Patterns of `info/exclude` belong to the repository's setup but are not versioned. Without
    /// them, files that the user ignores would become part of the result.
    async fn copy_exclude_file(&self, root: &Path) -> Result<(), NativeV2CliError> {
        let source = line(
            root,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "info/exclude",
            ],
        )
        .await?;
        let contents = match std::fs::read(&source) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            contents => contents,
        };
        let folder = self.git_folder().join("info");
        contents
            .and_then(|contents| {
                std::fs::create_dir_all(&folder)?;
                std::fs::write(folder.join("exclude"), contents)
            })
            .map_err(|error| {
                invalid(&format!(
                    "could not copy {source} into the checkout: {error}; check the file's \
                     permissions and free space"
                ))
            })
    }

    fn git_folder(&self) -> PathBuf {
        self.path.join(".git")
    }

    fn collected_index(&self) -> PathBuf {
        self.git_folder().join(COLLECTED_INDEX)
    }

    /// Records the final files as one commit on the start commit, whatever the run did with Git,
    /// writes the patch and creates the branch in the user's repository. The branch comes last, so
    /// a failure leaves none behind. Work that a commit cannot hold is such a failure: changes in
    /// a submodule and new content of Git LFS files exist only in this checkout.
    pub(super) async fn collect(
        &self,
        request: ResultRequest<'_>,
    ) -> Result<SourceRevisionId, NativeV2CliError> {
        let head = self.commit(&request).await?;
        self.refuse_unpublished_lfs_content(request.start, &head)
            .await?;
        let written = self.write_patch(&request, &head).await;
        let result = match written {
            Ok(()) => self.publish(&request, &head).await,
            error => error,
        };
        if result.is_err() {
            let _ = std::fs::remove_file(request.patch);
        }
        result.map(|()| head)
    }

    /// The files of repositories that the run created become ordinary files without their history.
    async fn commit(
        &self,
        request: &ResultRequest<'_>,
    ) -> Result<SourceRevisionId, NativeV2CliError> {
        let start = request.start.as_str();
        // The run may have left its index locked or in the middle of a merge. A copy keeps what it
        // says about tracked and skipped files without depending on that state.
        if !copy_index(&self.git_folder().join("index"), &self.collected_index())? {
            let mut read = self.collecting();
            read.args(["read-tree", start]);
            run(read, "read the start commit").await?;
        }
        let submodules = self.gitlinks(start).await?;
        self.open_new_repositories(&submodules).await?;
        let mut add = self.collecting();
        add.args(["-c", "core.safecrlf=false"])
            .args(["-c", "advice.addEmbeddedRepo=false"])
            .args(["add", "--all"]);
        run(add, "record the final files").await?;

        let tree = self.write_tree().await?;
        self.refuse_unrecorded_submodules(submodules, &tree).await?;
        self.commit_tree(&tree, request.start, request.message)
            .await
    }

    async fn write_tree(&self) -> Result<String, NativeV2CliError> {
        let mut write = self.collecting();
        write.arg("write-tree");
        answer(write, "write the final tree").await
    }

    /// One commit on `start`, or `start` itself when it has the same files.
    async fn commit_tree(
        &self,
        tree: &str,
        start: &SourceRevisionId,
        message: &str,
    ) -> Result<SourceRevisionId, NativeV2CliError> {
        let mut unchanged = self.collecting();
        unchanged.args(["rev-parse", "--verify", &format!("{start}^{{tree}}")]);
        if answer(unchanged, "read the start tree").await? == tree {
            return Ok(start.clone());
        }
        let (name, email) = delivery_identity(None);
        let mut commit = self.collecting();
        commit
            .env("GIT_AUTHOR_NAME", name)
            .env("GIT_AUTHOR_EMAIL", email)
            .env("GIT_COMMITTER_NAME", name)
            .env("GIT_COMMITTER_EMAIL", email)
            .env_remove("GIT_AUTHOR_DATE")
            .env_remove("GIT_COMMITTER_DATE")
            .args(["commit-tree", tree, "-p", start.as_str()])
            .args(["-m", message, "--no-gpg-sign"]);
        let head = answer(commit, "commit the final files").await?;
        SourceRevisionId::new(&head)
            .map_err(|_| invalid(&format!("Git answered with the invalid commit {head:?}")))
    }

    /// Git for the checkout's own repository, even when the run moved or reconfigured it.
    fn collecting(&self) -> Command {
        let mut command = git::command(&self.path);
        command
            .env("GIT_DIR", self.git_folder())
            .env("GIT_WORK_TREE", &self.path)
            .env("GIT_INDEX_FILE", self.collected_index())
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .args(["-c", "core.fsmonitor=false"]);
        command
    }

    async fn write_patch(
        &self,
        request: &ResultRequest<'_>,
        head: &SourceRevisionId,
    ) -> Result<(), NativeV2CliError> {
        let mut output = std::ffi::OsString::from("--output=");
        output.push(request.patch);
        let mut diff = self.collecting();
        diff.args(["diff-tree", "-r", "-p", "--binary", "--full-index"])
            .args(["--no-ext-diff", "--no-textconv", "--no-renames"])
            .args([
                "--no-color",
                "--ignore-submodules=none",
                "--submodule=short",
            ])
            .args(["--src-prefix=a/", "--dst-prefix=b/"])
            .arg(output)
            .args([request.start.as_str(), head.as_str()]);
        run(diff, "write the patch").await?;
        std::fs::File::open(request.patch)
            .and_then(|file| file.sync_all())
            .map_err(|error| {
                invalid(&format!(
                    "could not save {}: {error}; check free space",
                    request.patch.display()
                ))
            })
    }

    async fn publish(
        &self,
        request: &ResultRequest<'_>,
        head: &SourceRevisionId,
    ) -> Result<(), NativeV2CliError> {
        let mut fetch = transfer(request.repository);
        // Without a leading `+` an existing branch is not replaced by another history.
        fetch
            .arg(self.git_folder())
            .arg(format!("{head}:refs/heads/{}", request.branch));
        run(fetch, "bring the result into your repository").await
    }
}

/// A fetch between two repositories of this machine that changes nothing except what it names.
fn transfer(directory: &Path) -> Command {
    let mut command = git::command(directory);
    command
        // The caller may allow only network protocols, and only protocol 2 serves any commit.
        .env_remove("GIT_ALLOW_PROTOCOL")
        .args(["-c", "protocol.file.allow=always"])
        .args(["-c", "protocol.version=2"])
        .args(["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"])
        .args(["--no-prune", "--no-prune-tags", "--no-recurse-submodules"])
        .args(["--no-auto-maintenance", "--no-write-commit-graph"]);
    command
}

/// Copies the index with its time stamp, or answers `false` when there is none. Git compares the
/// time stamp with those of the files to find changes made right after the index was written.
fn copy_index(from: &Path, to: &Path) -> Result<bool, NativeV2CliError> {
    let copied = std::fs::metadata(from).and_then(|metadata| {
        std::fs::copy(from, to)?;
        std::fs::File::options()
            .write(true)
            .open(to)?
            .set_modified(metadata.modified()?)
    });
    match copied {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(invalid(&format!(
            "could not copy the index {}: {error}",
            from.display()
        ))),
    }
}

async fn tree(root: &Path, commit: &SourceRevisionId) -> Result<String, NativeV2CliError> {
    line(
        root,
        &["rev-parse", "--verify", &format!("{commit}^{{tree}}")],
    )
    .await
}

async fn line(root: &Path, arguments: &[&str]) -> Result<String, NativeV2CliError> {
    let mut command = git::command(root);
    command.args(arguments.iter().map(OsStr::new));
    answer(command, "describe the repository").await
}

async fn answer(command: Command, purpose: &str) -> Result<String, NativeV2CliError> {
    let output = succeeded(command, purpose).await?;
    Ok(output.stdout().trim_end_matches(['\r', '\n']).to_owned())
}

async fn run(command: Command, purpose: &str) -> Result<(), NativeV2CliError> {
    succeeded(command, purpose).await.map(drop)
}

async fn succeeded(command: Command, purpose: &str) -> Result<GitCommandOutput, NativeV2CliError> {
    let output = git::capture(command, DEADLINE).await?;
    if output.diagnostic().exit_status == Some(0) {
        return Ok(output);
    }
    Err(invalid(&format!(
        "Git could not {purpose}{}",
        git::reported(&output)
    )))
}
