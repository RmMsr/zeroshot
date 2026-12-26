use openengine_cluster_testkit::TemporaryDirectory;
use openengine_cluster_testkit::assertions::AssertValue as _;

use super::*;

#[test]
fn only_pointers_that_are_new_count_as_added() {
    let [changed, moved, replaced] = ["a", "b", "c"].map(|digit| digit.repeat(64));
    let mut patch = Vec::new();
    for line in [
        format!("+oid sha256:{changed}"),
        format!("-oid sha256:{replaced}"),
        format!("-oid sha256:{moved}"),
        format!("+oid sha256:{moved}"),
        format!(" oid sha256:{}", "d".repeat(64)),
        "+oid sha256:short".to_owned(),
        format!("+oid sha256:{}", "ä".repeat(32)),
    ] {
        patch.extend(line.as_bytes());
        patch.push(b'\n');
    }
    patch.extend(b"+\xff\xfe is not text\n\n");
    let folder = TemporaryDirectory::for_test("bench-pointers");
    let path = folder.as_path().join("patch");
    std::fs::write(&path, patch).assert_value();

    let added = added_objects(&path).assert_value();

    assert_eq!(added, BTreeSet::from([changed]));
}
