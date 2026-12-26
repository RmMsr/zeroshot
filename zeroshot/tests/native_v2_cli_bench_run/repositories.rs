//! Repositories inside the checkout, whose files Git leaves out of a commit.
use std::fs;
use std::path::PathBuf;

use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::json;

use super::fixture::{Fixture, Stored, git};
use super::{assert_patch_gives_branch, assert_uncollected, files};

/// Without an identity the commits of the agent would fail.
const IDENTITY: &str = "
export GIT_AUTHOR_NAME=a GIT_AUTHOR_EMAIL=a@example.invalid
export GIT_COMMITTER_NAME=a GIT_COMMITTER_EMAIL=a@example.invalid
new() { git init -q \"$1\"; echo made > \"$1/a.txt\"; }
commit() { git -C \"$1\" add .; git -C \"$1\" commit -qm made; }
";

#[test]
fn files_of_repositories_that_the_agent_created_are_ordinary_files() {
    let fixture = Fixture::new();
    for (name, commands, expected) in [
        (
            "with a commit",
            "new n; commit n; echo later > n/b.txt",
            &["n/a.txt", "n/b.txt"][..],
        ),
        ("without a commit", "new n", &["n/a.txt"]),
        ("without files", "git init -q n", &[]),
        (
            "worktree",
            "git worktree add -q wt; echo made > wt/a.txt",
            &["wt/a.txt", "wt/seed.txt"],
        ),
        (
            "staged and committed",
            "new n; commit n; git add n; new m; commit m; git add m; git commit -qm link; rm -rf m",
            &["n/a.txt"],
        ),
        (
            "staged and no repository any more",
            "new n; commit n; git add n; rm -rf n/.git",
            &["n/a.txt"],
        ),
        (
            "nested",
            "new n; new n/deep/inner; commit n/deep/inner; commit n",
            &["n/a.txt", "n/deep/inner/a.txt"],
        ),
        (
            "with ignored files",
            "new n; echo '*.log' > n/.gitignore; echo noise > n/x.log; commit n",
            &["n/.gitignore", "n/a.txt"],
        ),
        (
            "unusual names",
            "new ':(top)n'; commit ':(top)n'; new \"$(printf 'n\\377,x')\"",
            &["\"n\\377,x/a.txt\"", ":(top)n/a.txt"],
        ),
    ] {
        fixture.agent(&format!("{IDENTITY}{commands}\necho other > other.txt"));

        let stored = fixture.sampled(&[]);

        assert_eq!(stored.sample["outcome"]["status"], "succeeded", "{name}");
        let mut expected = [expected, &["other.txt", "seed.txt"]].concat();
        expected.sort_unstable();
        let mut files = files(&fixture, stored.text("branch"));
        files.sort_unstable();
        assert_eq!(files, expected, "{name}");
        assert_patch_gives_branch(&fixture, &stored);
        assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new(), "{name}");
    }
}

#[test]
fn ignored_repositories_stay_ignored() {
    let fixture = Fixture::new();
    fixture.agent(&format!(
        "{IDENTITY}echo cache/ > .gitignore; new cache/n; commit cache/n; new cache/n/inner"
    ));

    let stored = fixture.sampled(&[]);

    assert_eq!(
        files(&fixture, stored.text("branch")),
        [".gitignore", "seed.txt"]
    );
    assert_patch_gives_branch(&fixture, &stored);
}

/// The scenario starts from a commit with the submodule `lib`, which has the submodule `deep`.
fn with_submodule() -> Fixture {
    let mut fixture = Fixture::new();
    let library = fixture.path("library");
    let folder = library.to_str().assert_value();
    fixture.git(&["init", "--quiet", folder]);
    fs::write(library.join("lib.txt"), "library\n").assert_value();
    fs::write(library.join(".gitignore"), "*.log\n").assert_value();
    let link = |path: &str| format!("160000,{},{path}", fixture.later);
    git(&library, &["add", "."]);
    git(
        &library,
        &["update-index", "--add", "--cacheinfo", &link("deep")],
    );
    git(&library, &["commit", "--quiet", "--message", "library"]);
    let commit = git(&library, &["rev-parse", "HEAD"]);
    let link = format!("160000,{commit},lib");
    fixture.git(&["update-index", "--add", "--cacheinfo", &link]);
    fixture.git(&["commit", "--quiet", "--message", "submodule"]);
    fixture.start = fixture.git(&["rev-parse", "HEAD"]);
    fixture.scenario("fix", json!({}));
    fixture
}

const POPULATE: &str = "git clone -q \"$RECORD/../library\" lib\n";

#[test]
fn work_in_a_submodule_keeps_the_checkout() {
    for (commands, file, problem) in [
        ("echo made > lib/made", "lib/made", "submodule lib cannot"),
        // Git itself refuses this one.
        (
            "mkdir lib/.git; echo made > lib/made",
            "lib/made",
            "'lib/.git'",
        ),
        (
            "$POPULATE echo made > lib/made; echo other > other.txt",
            "lib/made",
            "submodule lib cannot",
        ),
        (
            "$POPULATE echo more >> lib/lib.txt",
            "lib/lib.txt",
            "submodule lib cannot",
        ),
        (
            "$POPULATE echo made > lib/made; commit lib",
            "lib/made",
            "folder lib is a repository at commit",
        ),
        (
            "$POPULATE echo made > lib/deep/made",
            "lib/deep/made",
            "submodule lib/deep cannot",
        ),
        (
            "$POPULATE git mv lib vendor; echo made > vendor/made",
            "vendor/made",
            "submodule vendor cannot",
        ),
        (
            "$POPULATE git mv lib vendor; echo made > vendor/made; commit vendor",
            "vendor/made",
            "folder vendor is a repository at commit",
        ),
        (
            "mkdir u; git update-index --add --cacheinfo \"160000,$(git rev-parse HEAD),u\"",
            "u",
            "folder u is a repository at commit",
        ),
    ] {
        let fixture = with_submodule();
        let commands = commands.replace("$POPULATE ", POPULATE);
        fixture.agent(&format!("{IDENTITY}{commands}"));

        let stored = Stored::incomplete(&fixture.bench_run(&["fix"]));

        let checkout = assert_uncollected(&fixture, &stored);
        assert!(checkout.join(file).exists(), "{commands}");
        let errors = &stored.errors;
        assert!(errors.contains(problem), "{commands}: {errors}");
    }
}

/// `git add` leaves the commits of such a submodule out without a word.
#[test]
fn commits_in_a_submodule_that_git_ignores_keep_the_checkout() {
    let fixture = with_submodule();
    // Git applies `ignore` only to an entry with the path of the submodule.
    fixture.agent(&format!(
        "{IDENTITY}{POPULATE}
        git config -f .gitmodules submodule.lib.path lib
        git config -f .gitmodules submodule.lib.url ./library
        git config -f .gitmodules submodule.lib.ignore all
        echo made > lib/made; commit lib"
    ));

    let stored = Stored::incomplete(&fixture.bench_run(&["fix"]));

    let checkout = assert_uncollected(&fixture, &stored);
    assert!(checkout.join("lib/made").exists());
    let errors = &stored.errors;
    let problem = "submodule lib cannot be recorded: it is at commit";
    assert!(errors.contains(problem), "{errors}");
}

#[test]
fn submodules_without_new_work_do_not_get_in_the_way() {
    let fixture = with_submodule();
    for (commands, submodule) in [
        (String::new(), true),
        (format!("{POPULATE}echo noise > lib/build.log"), true),
        (
            "rm -r lib; mkdir lib; echo made > lib/made".to_owned(),
            false,
        ),
    ] {
        let removed = if submodule {
            ""
        } else {
            "git rm -q --cached lib"
        };
        fixture.agent(&format!("{commands}\n{removed}\necho done > added.txt"));

        let stored = fixture.sampled(&[]);

        let expected = if submodule { "lib" } else { "lib/made" };
        let files = files(&fixture, stored.text("branch"));
        assert_eq!(files, ["added.txt", "later.txt", expected, "seed.txt"]);
        assert_patch_gives_branch(&fixture, &stored);
        assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new());
    }
}

#[test]
fn a_moved_submodule_stays_a_submodule() {
    let fixture = with_submodule();
    let commit = fixture.git(&["rev-parse", &format!("{}:lib", fixture.start)]);
    for (commands, path) in [
        ("git mv lib vendor".to_owned(), "vendor"),
        ("mkdir v; git mv lib v/lib".to_owned(), "v/lib"),
        (format!("{POPULATE}git mv lib vendor"), "vendor"),
    ] {
        fixture.agent(&commands);

        let stored = fixture.sampled(&[]);

        assert_eq!(stored.sample["outcome"]["status"], "succeeded");
        let branch = stored.text("branch");
        assert_eq!(files(&fixture, branch), ["later.txt", "seed.txt", path]);
        assert_eq!(
            fixture.git(&["ls-tree", branch, path]),
            format!("160000 commit {commit}\t{path}"),
            "{commands}"
        );
        assert_patch_gives_branch(&fixture, &stored);
        assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new(), "{commands}");
    }
}
