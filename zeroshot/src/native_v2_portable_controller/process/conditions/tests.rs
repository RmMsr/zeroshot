use openengine_cluster_protocol::HarnessId;
use openengine_cluster_testkit::assertions::AssertValue as _;

use super::*;

fn paths(directory: &tempfile::TempDir) -> PortableControllerPaths {
    let storage = directory.path().join("run");
    crate::execution::platform::create_private_directory(&storage).assert_value();
    PortableControllerPaths::new(storage)
}

fn conditions(version: &str) -> ControllerConditions {
    ControllerConditions {
        harness_versions: HarnessVersions::from([(
            HarnessId::new("codex").assert_value(),
            version.to_owned(),
        )]),
        lessons_digest: None,
    }
}

#[test]
fn the_record_is_read_back_and_replaced_as_a_whole() {
    let directory = tempfile::tempdir().assert_value();
    let paths = paths(&directory);
    for version in ["0.155.0", "0.156.0"] {
        conditions(version).record(&paths).assert_value();
        assert_eq!(
            ControllerConditions::read(&paths),
            Some(conditions(version))
        );
    }
    let files: Vec<_> = std::fs::read_dir(paths.storage())
        .assert_value()
        .map(|entry| entry.assert_value().path())
        .collect();
    assert_eq!(files, [paths.conditions()]);
}

#[test]
fn a_missing_or_damaged_record_is_unknown() {
    let directory = tempfile::tempdir().assert_value();
    let paths = paths(&directory);
    assert_eq!(ControllerConditions::read(&paths), None);
    let oversized = format!(
        r#"{{"harnessVersions":{{}},"lessonsDigest":null}}{}"#,
        " ".repeat(usize::try_from(MAX_BYTES).assert_value())
    );
    for damaged in [
        "",
        r#"{"harnessVersions":{"#,
        r#"{"harnessVersions":{},"lessonsDigest":"short"}"#,
        r#"{"harnessVersions":{},"lessonsDigest":null,"later":1}"#,
        &oversized,
    ] {
        replace_private_file(paths.storage(), &paths.conditions(), damaged.as_bytes())
            .assert_value();
        assert_eq!(ControllerConditions::read(&paths), None, "{damaged:.60}");
    }
    std::fs::remove_file(paths.conditions()).assert_value();
    std::fs::create_dir(paths.conditions()).assert_value();
    assert_eq!(ControllerConditions::read(&paths), None);
}
