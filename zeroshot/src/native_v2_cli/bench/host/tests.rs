use openengine_cluster_testkit::TemporaryDirectory;
use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};

use super::*;

const RELEASE: &str = "# comment\nPRETTY_NAME=\"Fedora Linux 43 (Workstation Edition)\"\n\
                       NAME=\"Fedora Linux\"\nVERSION_ID=43\n";
const PROCESSORS: &str = "processor\t: 0\nmodel\t\t: 97\nmodel name\t: AMD Ryzen 9: 7900X\n\n\
                          processor\t: 1\nmodel name\t: other\n";
const MEMORY: &str = "MemTotal:       15988048 kB\nMemFree:          512000 kB\n";

fn system(name: &str, version: Option<&str>) -> OperatingSystem {
    OperatingSystem {
        name: name.to_owned(),
        version: version.map(str::to_owned),
    }
}

#[test]
fn linux_files_describe_the_machine() {
    let machine = linux::parse(RELEASE, PROCESSORS, MEMORY);
    assert_eq!(machine.operating_system, system("Fedora Linux", Some("43")));
    assert_eq!(machine.cpu_model.as_deref(), Some("AMD Ryzen 9: 7900X"));
    assert_eq!(machine.memory_bytes, Some(15_988_048 * 1024));
}

#[test]
fn missing_and_damaged_values_are_unknown() {
    for (release, processors, memory) in [
        ("", "", ""),
        (
            "NAME=\"\"\nVERSION_ID=\n",
            "processor\t: 0\nCPU part\t: 0xd0c\n",
            "MemTotal: many kB\n",
        ),
        (
            "NAME_LIKE=other\n",
            "model name\t:\n",
            "MemTotal: 99999999999999999999 kB\n",
        ),
        ("NAME", "model name", "MemTotal: 18446744073709551615 kB\n"),
    ] {
        let machine = linux::parse(release, processors, memory);
        assert_eq!(machine.operating_system, system("Linux", None));
        assert_eq!(machine.cpu_model, None);
        assert_eq!(machine.memory_bytes, None);
    }
}

#[test]
fn release_values_may_be_quoted_in_every_way_of_a_shell() {
    for (value, expected) in [
        ("Debian", "Debian"),
        ("'Debian GNU/Linux'", "Debian GNU/Linux"),
        (r#""A \"quoted\" \$name""#, r#"A "quoted" $name"#),
        (r"'literal \n'", r"literal \n"),
    ] {
        let machine = linux::parse(&format!("NAME={value}\n"), "", "");
        assert_eq!(machine.operating_system.name, expected);
    }
}

#[test]
fn this_machine_is_described() {
    let state = TemporaryDirectory::for_test("bench-host");
    let host = Host::describe(state.as_path());
    assert!(host.id.is_some());
    assert!(!host.operating_system.name.is_empty());
    assert!(host.cores.is_some_and(|cores| cores > 0));
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    assert!(host.memory_bytes.is_some_and(|bytes| bytes > 1024 * 1024));
    // Linux does not tell these on every machine.
    #[cfg(any(target_os = "macos", windows))]
    {
        assert!(host.operating_system.version.is_some());
        assert!(host.cpu_model.is_some());
    }
    assert_eq!(Host::describe(state.as_path()), host);
}

#[test]
fn simultaneous_first_runs_agree_on_one_private_id() {
    let state = TemporaryDirectory::for_test("bench-host-id");
    let folder = state.as_path().join(FOLDER);
    let start = std::sync::Barrier::new(8);
    let ids: Vec<_> = std::thread::scope(|scope| {
        let first_runs: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    host_id(&folder).assert_value()
                })
            })
            .collect();
        first_runs
            .into_iter()
            .map(|run| run.join().assert_value())
            .collect()
    });
    assert_eq!(ids, vec![ids[0]; 8]);
    assert_eq!(ids[0].get_version_num(), 4);
    let files: Vec<_> = std::fs::read_dir(&folder)
        .assert_value()
        .map(|entry| entry.assert_value().file_name())
        .collect();
    assert_eq!(files, [ID_FILE]);
    private_file(&folder.join(ID_FILE), FileAccess::Read).assert_value();
}

#[test]
fn an_id_that_cannot_be_stored_or_read_is_unknown() {
    let state = TemporaryDirectory::for_test("bench-host-id-error");
    let blocked = state.as_path().join("blocked");
    std::fs::write(&blocked, "a file instead of a folder").assert_value();
    assert_eq!(Host::describe(&blocked).id, None);

    let folder = state.as_path().join(FOLDER);
    host_id(&folder).assert_value();
    std::fs::write(folder.join(ID_FILE), "damaged").assert_value();
    host_id(&folder).assert_error();
    assert_eq!(Host::describe(state.as_path()).id, None);
}
