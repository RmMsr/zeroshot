//! Git LFS keeps the content of its files outside the commit, in a folder of the checkout.
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, ErrorKind};
use std::path::{Path, PathBuf};

use openengine_cluster_protocol::SourceRevisionId;

use super::{Checkout, DEADLINE, git, invalid, run};
use crate::native_v2_cli::NativeV2CliError;

const POINTERS: &str = "zeroshot-pointers";
const OBJECT_LINE: &[u8] = b"oid sha256:";

impl Checkout {
    /// Fails when files of `head` point to content that exists only in this checkout.
    pub(super) async fn refuse_unpublished_lfs_content(
        &self,
        start: &SourceRevisionId,
        head: &SourceRevisionId,
    ) -> Result<(), NativeV2CliError> {
        let Some(objects) = self.lfs_objects().await? else {
            return Ok(());
        };
        let pointers = self.git_folder().join(POINTERS);
        let mut output = OsString::from("--output=");
        output.push(&pointers);
        let mut diff = self.collecting();
        // `result.patch` can hold a pointer file as binary data, which `--text` rules out here.
        diff.args(["diff-tree", "-r", "-p", "--text", "--unified=0"])
            .args(["--no-ext-diff", "--no-textconv", "--no-renames"])
            .args(["--no-color", "-G^oid sha256:"])
            .arg(output)
            .args([start.as_str(), head.as_str()]);
        run(diff, "list the changed Git LFS files").await?;
        let added = added_objects(&pointers).map_err(|error| {
            invalid(&format!(
                "could not read the list of changed Git LFS files {}: {error}",
                pointers.display()
            ))
        })?;
        let unpublished = added.iter().any(|object| {
            let folder = objects.join(&object[..2]).join(&object[2..4]);
            folder.join(object).exists()
        });
        if unpublished {
            return Err(invalid(
                "the run created or changed Git LFS files, and a commit holds only pointers to \
                 their content, which is in the kept checkout",
            ));
        }
        Ok(())
    }

    /// The object folder as Git LFS finds it, or `None` when it is missing or outside the
    /// checkout and therefore survives.
    async fn lfs_objects(&self) -> Result<Option<PathBuf>, NativeV2CliError> {
        let mut config = self.collecting();
        config.args(["config", "--get", "lfs.storage"]);
        let output = git::capture(config, DEADLINE).await?;
        let storage = match output.diagnostic().exit_status {
            Some(0) if output.stdout_valid_utf8() && !output.stdout_truncated() => {
                output.stdout().trim_end_matches(['\r', '\n'])
            }
            Some(1) => "",
            _ => {
                return Err(invalid(&format!(
                    "Git could not read the setting lfs.storage{}",
                    git::reported(&output)
                )));
            }
        };
        let storage = if storage.is_empty() { "lfs" } else { storage };
        let objects = self.git_folder().join(storage).join("objects");
        match std::fs::canonicalize(&objects) {
            Ok(objects) => Ok(objects.starts_with(&self.path).then_some(objects)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(invalid(&format!(
                "could not read the Git LFS folder {}: {error}",
                objects.display()
            ))),
        }
    }
}

/// Object IDs of pointers in added lines. One that is also in a removed line was only moved.
fn added_objects(patch: &Path) -> std::io::Result<BTreeSet<String>> {
    let mut added = BTreeSet::new();
    let mut removed = BTreeSet::new();
    for line in BufReader::new(std::fs::File::open(patch)?).split(b'\n') {
        let line = line?;
        let Some((sign, text)) = line.split_first() else {
            continue;
        };
        let objects = match sign {
            b'+' => &mut added,
            b'-' => &mut removed,
            _ => continue,
        };
        if let Some(object) = text.strip_prefix(OBJECT_LINE).and_then(object_id) {
            objects.insert(object);
        }
    }
    Ok(added.difference(&removed).cloned().collect())
}

fn object_id(line: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(line).ok()?.trim_end_matches('\r');
    (text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| text.to_owned())
}

#[cfg(test)]
#[path = "lfs/tests.rs"]
mod tests;
