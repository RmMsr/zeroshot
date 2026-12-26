//! Repositories inside the checkout. Git records a repository in a folder as a link to one of its
//! commits, and the files behind that link would be gone with the checkout.
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, ErrorKind};
use std::path::{Path, PathBuf};

use tokio::process::Command;

use super::{Checkout, DEADLINE, answer, git, invalid, run};
use crate::native_v2_cli::NativeV2CliError;

/// The linked commit of each path. In a start commit these are its submodules.
pub(super) type Gitlinks = BTreeMap<PathBuf, String>;

const LISTING: &str = "zeroshot-listing";
const GITLINK: &str = "160000";
/// Git lists a path with an unresolved merge conflict without a mode.
const UNMERGED: &str = "000000";

struct Listed {
    mode: String,
    object: String,
    path: PathBuf,
}

impl Checkout {
    pub(super) async fn gitlinks(&self, tree: &str) -> Result<Gitlinks, NativeV2CliError> {
        self.gitlinks_of(self.collecting(), tree).await
    }

    /// `git` selects the repository that holds `tree`.
    async fn gitlinks_of(
        &self,
        mut git: Command,
        tree: &str,
    ) -> Result<Gitlinks, NativeV2CliError> {
        git.args(["diff-tree", "-r"]);
        let listed = self.list(git, Some(tree)).await?;
        Ok(listed
            .into_iter()
            .filter(|entry| entry.mode == GITLINK)
            .map(|entry| (entry.path, entry.object))
            .collect())
    }

    /// Everything that `diff` finds beyond the empty tree. Git writes the list to a file, because
    /// captured output has a limit that a large repository exceeds.
    async fn list(
        &self,
        mut diff: Command,
        tree: Option<&str>,
    ) -> Result<Vec<Listed>, NativeV2CliError> {
        let mut empty = self.collecting();
        empty.args(["hash-object", "-t", "tree", "--stdin"]);
        let empty = answer(empty, "name the empty tree").await?;
        let listing = self.git_folder().join(LISTING);
        let mut output = OsString::from("--output=");
        output.push(&listing);
        diff.args(["--raw", "-z", "--no-abbrev", "--no-renames"])
            .arg("--ignore-submodules=none")
            .arg(output)
            .arg(empty)
            .args(tree);
        run(diff, "list the recorded files").await?;
        read_listing(&listing).map_err(|error| {
            invalid(&format!(
                "could not read the list of recorded files {}: {error}",
                listing.display()
            ))
        })
    }

    /// Prepares the copied index so that `git add` records the files of repositories that the run
    /// created. An index entry below a folder makes Git descend into it instead of linking it.
    pub(super) async fn open_new_repositories(
        &self,
        submodules: &Gitlinks,
    ) -> Result<(), NativeV2CliError> {
        let mut index = self.collecting();
        index.args(["diff-index", "--cached"]);
        for entry in self.list(index, None).await? {
            let linked = entry.mode == GITLINK
                || (entry.mode == UNMERGED && self.path.join(&entry.path).is_dir());
            if linked && !submodules.contains_key(&entry.path) {
                let mut remove = self.collecting();
                remove
                    .args(["update-index", "--force-remove", "--"])
                    .arg(&entry.path);
                run(remove, "take a new repository out of the index").await?;
            }
        }
        let repositories = self.new_repositories(submodules).await?;
        if repositories.is_empty() {
            return Ok(());
        }
        let mut blob = self.collecting();
        blob.args(["hash-object", "-w", "--stdin"]);
        let blob = answer(blob, "write an empty file").await?;
        // No such file exists, so `git add` drops the entry again.
        let placeholder = format!(".zeroshot-{}", uuid::Uuid::now_v7());
        for repository in repositories {
            let mut entry = OsString::from(format!("100644,{blob},"));
            entry.push(repository.join(&placeholder));
            let mut add = self.collecting();
            add.args(["update-index", "--add", "--replace", "--cacheinfo"])
                .arg(entry);
            run(add, "open a new repository").await?;
        }
        Ok(())
    }

    /// Folders with a `.git` of their own that are neither ignored nor part of a submodule.
    async fn new_repositories(
        &self,
        submodules: &Gitlinks,
    ) -> Result<Vec<PathBuf>, NativeV2CliError> {
        let mut found = Vec::new();
        let mut folders = vec![PathBuf::new()];
        while let Some(folder) = folders.pop() {
            let (subfolders, repository) = match subfolders(&self.path.join(&folder)) {
                Ok(contents) => contents,
                Err(_) if self.ignores(&folder).await? => continue,
                Err(error) => return Err(self.unreadable(&folder, &error)),
            };
            for name in subfolders {
                let path = folder.join(name);
                if !submodules.contains_key(&path) {
                    folders.push(path);
                }
            }
            if repository && !folder.as_os_str().is_empty() && !self.ignores(&folder).await? {
                found.push(folder);
            }
        }
        Ok(found)
    }

    fn unreadable(&self, folder: &Path, error: &std::io::Error) -> NativeV2CliError {
        invalid(&format!(
            "could not read the folder {}: {error}",
            self.path.join(folder).display()
        ))
    }

    async fn ignores(&self, folder: &Path) -> Result<bool, NativeV2CliError> {
        let mut check = self.collecting();
        check
            .args(["check-ignore", "--quiet", "--"])
            // A leading `:` would have a special meaning.
            .arg(Path::new(".").join(folder));
        let output = git::capture(check, DEADLINE).await?;
        match output.diagnostic().exit_status {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(invalid(&format!(
                "Git could not tell whether {} is ignored{}",
                folder.display(),
                git::reported(&output)
            ))),
        }
    }

    /// Fails when `tree` leaves out work in a submodule: another commit, which may exist only
    /// here, or files, which Git does not look at. Files that the submodule ignores may be lost
    /// like all ignored files.
    pub(super) async fn refuse_unrecorded_submodules(
        &self,
        start: Gitlinks,
        tree: &str,
    ) -> Result<(), NativeV2CliError> {
        let links = self.gitlinks(tree).await?;
        for (path, commit) in &links {
            if start.get(path) != Some(commit) {
                return Err(invalid(&format!(
                    "the folder {} is a repository at commit {commit}, which only this checkout \
                     may have",
                    path.display()
                )));
            }
        }
        let mut folders: Vec<PathBuf> = links.into_keys().collect();
        while let Some(folder) = folders.pop() {
            if self.is_populated(&folder).await? {
                let nested = self
                    .gitlinks_of(self.inside(&folder), "HEAD")
                    .await
                    .map_err(|error| unrecorded(&folder, &error.to_string()))?;
                folders.extend(nested.into_keys().map(|path| folder.join(path)));
            }
        }
        Ok(())
    }

    /// Whether the submodule in `folder` is checked out. Fails when it holds unrecorded files.
    async fn is_populated(&self, folder: &Path) -> Result<bool, NativeV2CliError> {
        let path = self.path.join(folder);
        match std::fs::read_dir(&path).map(|mut entries| entries.next().is_none()) {
            Ok(false) => {}
            Ok(true) => return Ok(false),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(self.unreadable(folder, &error)),
        }
        if path.join(".git").symlink_metadata().is_err() {
            return Err(unrecorded(folder, "it is not checked out but has files"));
        }
        let mut status = self.inside(folder);
        status
            .args(["--no-optional-locks", "status", "--porcelain"])
            .args(["--untracked-files=all", "--ignore-submodules=none"]);
        match answer(status, "compare it with its commit").await {
            Ok(changes) if changes.is_empty() => Ok(true),
            Ok(_) => Err(unrecorded(folder, "it has new or changed files")),
            Err(error) => Err(unrecorded(folder, &error.to_string())),
        }
    }

    /// Git for the repository in `folder` alone. If that is damaged, Git must fail instead of
    /// answering for the checkout around it.
    fn inside(&self, folder: &Path) -> Command {
        let path = self.path.join(folder);
        let mut command = git::command(&path);
        command
            .env("GIT_CEILING_DIRECTORIES", path.parent().unwrap_or(&path))
            .args(["-c", "core.fsmonitor=false"]);
        command
    }
}

fn unrecorded(folder: &Path, problem: &str) -> NativeV2CliError {
    invalid(&format!(
        "the content of submodule {} cannot be recorded: {problem}",
        folder.display()
    ))
}

/// Names of the folders in `folder`, without following links, and whether it has a `.git`.
fn subfolders(folder: &Path) -> std::io::Result<(Vec<OsString>, bool)> {
    let mut names = Vec::new();
    let mut repository = false;
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name() == ".git" {
            repository = true;
        } else if entry.file_type()?.is_dir() {
            names.push(entry.file_name());
        }
    }
    Ok((names, repository))
}

/// Reads `:OLDMODE MODE OLDOBJECT OBJECT STATUS`, then the path, each ended by a zero byte.
fn read_listing(path: &Path) -> std::io::Result<Vec<Listed>> {
    let malformed = || std::io::Error::new(ErrorKind::InvalidData, "unexpected format");
    let mut entries = Vec::new();
    let mut fields = BufReader::new(std::fs::File::open(path)?).split(0);
    while let Some(description) = fields.next() {
        let description = String::from_utf8(description?).map_err(|_| malformed())?;
        let mut words = description.split(' ').skip(1);
        let (Some(mode), Some(_), Some(object)) = (words.next(), words.next(), words.next()) else {
            return Err(malformed());
        };
        let path = fields.next().ok_or_else(malformed)??;
        entries.push(Listed {
            mode: mode.to_owned(),
            object: object.to_owned(),
            path: native_path(path).ok_or_else(malformed)?,
        });
    }
    Ok(entries)
}

#[cfg(unix)]
fn native_path(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    Some(OsString::from_vec(bytes).into())
}

#[cfg(not(unix))]
fn native_path(bytes: Vec<u8>) -> Option<PathBuf> {
    String::from_utf8(bytes).ok().map(PathBuf::from)
}
