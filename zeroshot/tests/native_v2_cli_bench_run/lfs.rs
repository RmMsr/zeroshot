//! Git LFS files. `git-lfs` itself is not needed: its clean filter is replaced by a script that
//! stores the content and prints the pointer in the same way.
use std::fs;
use std::path::PathBuf;

use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::json;

use super::fixture::{Fixture, Stored};
use super::{assert_uncollected, files};

const CLEAN: &str = r#"
set -eu
git_folder=$(cd "$(git rev-parse --git-dir)" && pwd)
storage=$(git config lfs.storage || echo lfs)
case $storage in /*) ;; *) storage=$git_folder/$storage ;; esac
mkdir -p "$storage/tmp"
content=$(mktemp "$storage/tmp/XXXXXX")
cat > "$content"
if head -c 40 "$content" | grep -q '^version https://git-lfs'; then
    cat "$content"
    exit
fi
id=$(sha256sum < "$content" | cut -c 1-64)
size=$(wc -c < "$content")
folder=$storage/objects/$(echo "$id" | cut -c 1-2)/$(echo "$id" | cut -c 3-4)
mkdir -p "$folder"
mv "$content" "$folder/$id"
printf 'version https://git-lfs.github.com/spec/v1\noid sha256:%s\nsize %s\n' "$id" "$size"
"#;

/// The SHA-256 of `content of old.bin` and a line feed.
const OLD: &str = "8b1c0101d6e9d6dcb321d7cf5b72d1d9a1058b814072618b6c987b3e964bb53d";

/// The scenario starts from a commit with the pointer file `old.bin`.
fn with_lfs_file() -> Fixture {
    let mut fixture = Fixture::new();
    let script = fixture.path("clean.sh");
    fs::write(&script, CLEAN).assert_value();
    let config = fixture.path("gitconfig");
    let filter = format!(
        "[filter \"lfs\"]\nclean = sh {}\nsmudge = cat\nrequired = true\n",
        script.display()
    );
    fs::write(config, filter).assert_value();
    let attributes = "*.bin filter=lfs diff=lfs merge=lfs -text\n*.raw filter=lfs -diff\n";
    fixture.commit("attributes", ".gitattributes", attributes);
    let pointer =
        format!("version https://git-lfs.github.com/spec/v1\noid sha256:{OLD}\nsize 19\n");
    fixture.start = fixture.commit("old file", "old.bin", &pointer);
    fixture.scenario("fix", json!({}));
    fixture
}

fn bench_run(fixture: &Fixture) -> std::process::Output {
    fixture
        .command(&["bench", "run", "fix"])
        .env("GIT_CONFIG_GLOBAL", fixture.path("gitconfig"))
        .output()
        .assert_value()
}

#[test]
fn new_content_of_lfs_files_keeps_the_checkout() {
    for (commands, file) in [
        ("echo new content > old.bin", "old.bin"),
        ("echo new content > new.bin; echo x > other.txt", "new.bin"),
        ("echo new content > new.raw", "new.raw"),
        (
            "git config lfs.storage elsewhere; echo new content > new.bin",
            "new.bin",
        ),
    ] {
        let fixture = with_lfs_file();
        fixture.agent(commands);

        let stored = Stored::incomplete(&bench_run(&fixture));

        let checkout = assert_uncollected(&fixture, &stored);
        let kept = fs::read_to_string(checkout.join(file)).assert_value();
        assert_eq!(kept, "new content\n", "{commands}");
        assert!(stored.errors.contains("Git LFS"), "{}", stored.errors);
    }
}

#[test]
fn lfs_files_whose_content_is_not_lost_are_collected() {
    let fixture = with_lfs_file();
    let changed = [
        ".gitattributes",
        "added.txt",
        "later.txt",
        "old.bin",
        "seed.txt",
    ];
    let moved = [
        ".gitattributes",
        "added.txt",
        "later.txt",
        "moved.bin",
        "seed.txt",
    ];
    for (commands, expected) in [
        ("true", changed),
        // What `git lfs pull` leaves behind.
        (
            "echo content of old.bin > old.bin; git add old.bin",
            changed,
        ),
        ("echo content of old.bin > moved.bin; rm old.bin", moved),
        (
            "git config lfs.storage \"$RECORD/lfs\"; echo new content > old.bin",
            changed,
        ),
    ] {
        fixture.agent(&format!("{commands}\necho done > added.txt"));

        let stored = Stored::printed(&bench_run(&fixture));

        assert_eq!(
            files(&fixture, stored.text("branch")),
            expected,
            "{commands}"
        );
        assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new(), "{commands}");
    }
}
