//! Benchmark runs recall the lessons of the user's repository and never change them.
use std::path::PathBuf;

use openengine_cluster_protocol::CompiledGraphIr;
use openengine_cluster_testkit::assertions::AssertValue;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::fixture::{Fixture, Stored};

const GRAPH_ADVICE: &str = "Advice for the worker of this graph.";
const REPOSITORY_ADVICE: &str = "Advice about the seed file.";

fn store(fixture: &Fixture) -> PathBuf {
    fixture.path("state/active-memory/lessons.sqlite3")
}

/// A fixture with recall and learning configured.
fn learning_fixture() -> Fixture {
    let fixture = Fixture::new();
    let mut plan = fixture.read("runtime.json");
    plan["activeMemory"] = json!({"repository": true, "graph": true});
    fixture.write("runtime.json", &plan);
    fixture.write("input.json", &Value::Null);
    fixture
}

fn normal_run(fixture: &Fixture) -> String {
    let mut plan = fixture.read("runtime.json");
    plan["globalAgents"] = json!({"postmortem": {"enabled": false}});
    fixture.write("normal.json", &plan);
    fixture.agent("true");
    let output = fixture.zeroshot(&[
        "run",
        "--title",
        "Normal run",
        "--graph",
        "graph.json",
        "--input",
        "input.json",
        "--runtime-config",
        "normal.json",
    ]);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    let receipt = String::from_utf8(output.stdout).assert_value();
    let receipt: Value = serde_json::from_str(receipt.lines().next().assert_value()).assert_value();
    receipt["runId"].as_str().assert_value().to_owned()
}

fn admitted(fixture: &Fixture, run: &str) -> Value {
    let ledger = fixture.path("state/runs").join(run).join("runs.sqlite3");
    let stored: String = Connection::open(ledger)
        .assert_value()
        .query_row("SELECT stored_json FROM v2_runs", [], |row| row.get(0))
        .assert_value();
    let stored: Value = serde_json::from_str(&stored).assert_value();
    stored["admitted"].clone()
}

fn graph_hash(fixture: &Fixture, run: &str) -> String {
    let graph = admitted(fixture, run)["graph"].clone();
    let graph: CompiledGraphIr = serde_json::from_value(graph).assert_value();
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&graph).assert_value())
    )
}

fn seed(fixture: &Fixture, repository: &str, graph_hash: &str) {
    insert(
        fixture,
        ("seeded-graph", GRAPH_ADVICE),
        json!({"kind": "graph", "graph_hash": graph_hash, "node_id": "worker",
            "repository": null}),
    );
    seed_repository(
        fixture,
        ("seeded-repository", REPOSITORY_ADVICE),
        repository,
    );
}

fn seed_repository(fixture: &Fixture, lesson: (&str, &str), repository: &str) {
    let repository = format!("repo:{:x}", Sha256::digest(repository.as_bytes()));
    insert(
        fixture,
        lesson,
        json!({"kind": "repository", "repository": repository, "files": ["seed.txt"],
            "folders": [], "identifiers": [], "keyword_groups": []}),
    );
}

/// Stores the lesson as a write of Zeroshot does, which also counts the write.
fn insert(fixture: &Fixture, (id, advice): (&str, &str), scope: Value) {
    let database = Connection::open(store(fixture)).assert_value();
    database
        .execute(
            "UPDATE active_memory_meta SET generation = generation + 1",
            [],
        )
        .assert_value();
    let lesson = json!({
        "schema_version": 1, "id": id, "revision": 1, "scope": scope, "title": "Seeded",
        "recommendation": advice,
        "evidence": {"run_id": "seed", "node_id": "worker", "references": ["seed"],
            "costly_recurring_reason": "seeded by a test"},
    });
    let of = |name: &str| scope[name].as_str();
    database
        .execute(
            "INSERT INTO active_memory_records
             (id,revision,deleted,kind,repository,graph_hash,node_id,body,timestamp_revision)
             VALUES(?1,1,0,?2,?3,?4,?5,?6,1)",
            params![
                id,
                of("kind"),
                of("repository"),
                of("graph_hash"),
                of("node_id"),
                lesson.to_string()
            ],
        )
        .assert_value();
}

fn lessons(fixture: &Fixture) -> Vec<String> {
    let database = Connection::open(store(fixture)).assert_value();
    let mut lessons = Vec::new();
    for query in [
        "SELECT json_array(generation) FROM active_memory_meta",
        "SELECT json_array(id,revision,deleted,kind,repository,graph_hash,node_id,body)
         FROM active_memory_records ORDER BY id",
        "SELECT json_array(id,receipt) FROM active_memory_initializations ORDER BY id",
    ] {
        let mut statement = database.prepare(query).assert_value();
        let rows = statement.query_map([], |row| row.get(0)).assert_value();
        lessons.extend(rows.map(|row| row.assert_value()));
    }
    lessons
}

/// Seeds lessons for the repository that a normal run belongs to and benchmarks it.
fn assert_recalled_and_unchanged(fixture: &Fixture, repository: &str) {
    let normal = normal_run(fixture);
    seed(fixture, repository, &graph_hash(fixture, &normal));
    let before = lessons(fixture);
    // A normal run proves that the seeded scopes are the real ones.
    normal_run(fixture);
    let turn = fixture.turns();

    let stored = fixture.sampled(&["--warmup"]);

    assert_eq!(
        stored.sample["outcome"]["status"], "succeeded",
        "{}",
        stored.errors
    );
    assert_eq!(fixture.turns(), turn + 2, "no postmortem agent may run");
    for turn in turn..=turn + 2 {
        let prompt = fixture.recorded(&format!("prompt-{turn}"));
        assert!(prompt.contains(GRAPH_ADVICE), "{turn}: {prompt}");
        let hook = fixture.recorded(&format!("hook-{turn}"));
        assert!(hook.contains(REPOSITORY_ADVICE), "{turn}: {hook}");
    }
    assert_eq!(lessons(fixture), before);
    let admitted = admitted(fixture, stored.text("runId"));
    let postmortem = admitted.pointer("/runtime/globalAgents/postmortem/enabled");
    assert_eq!(postmortem, Some(&json!(false)));
}

#[test]
fn lessons_of_a_repository_with_a_remote_are_recalled() {
    let fixture = learning_fixture();
    let url = "https://github.com/acme/widgets.git";
    fixture.git(&["remote", "add", "origin", url]);
    fixture.git(&["config", "branch.trunk.remote", "origin"]);
    fixture.git(&["config", "branch.trunk.merge", "refs/heads/trunk"]);

    assert_recalled_and_unchanged(&fixture, "forge:source.github/acme/widgets");
}

#[test]
fn lessons_of_a_repository_without_a_source_are_recalled() {
    let fixture = learning_fixture();
    let repository = format!("local:{}", fixture.repository.display());

    assert_recalled_and_unchanged(&fixture, &repository);
}

#[test]
fn the_fingerprint_covers_the_lessons_that_the_run_reads_and_no_others() {
    let fixture = learning_fixture();
    normal_run(&fixture);
    let repository = format!("local:{}", fixture.repository.display());
    let measured = || {
        let sample = fixture.sampled(&[]).sample;
        let digest = sample["conditions"]["activeMemory"]["lessonsDigest"].clone();
        assert!(digest.is_string(), "{digest}");
        (digest, sample["fingerprint"].clone())
    };
    let without = measured();
    assert_eq!(without.0, format!("{:x}", Sha256::digest("[]")));

    seed_repository(&fixture, ("other", "Other advice."), "local:/elsewhere");
    assert_eq!(measured(), without);

    seed_repository(&fixture, ("own", REPOSITORY_ADVICE), &repository);
    let with = measured();
    assert_ne!(with.0, without.0);
    assert_ne!(with.1, without.1);
}

#[test]
fn an_unreadable_lessons_store_is_unknown_and_does_not_fail_the_run() {
    let fixture = learning_fixture();
    normal_run(&fixture);
    std::fs::write(store(&fixture), "no database ".repeat(1000)).assert_value();

    let stored = fixture.sampled(&[]);

    assert_eq!(
        stored.sample["outcome"]["status"], "succeeded",
        "{}",
        stored.errors
    );
    assert_eq!(
        stored.sample["conditions"]["activeMemory"],
        json!({"repository": true, "graph": true, "lessonsDigest": null})
    );
}

#[test]
fn memory_init_does_not_learn_from_benchmark_runs() {
    let fixture = learning_fixture();
    let normal = normal_run(&fixture);
    let removed = fixture.sampled(&[]);
    // A branch that appears during the run keeps the result from being stored, and with it the
    // complete checkout stays.
    let repository = fixture.repository.display();
    fixture.agent(&format!("git -C '{repository}' branch zeroshot-bench"));
    fixture.git(&["branch", "--quiet", "-D", removed.text("branch")]);
    let kept = Stored::incomplete(&fixture.bench_run(&["fix"]));
    assert_eq!(fixture.checkouts().len(), 1);
    let session = fixture.path("session");
    let folder = session.to_str().assert_value();

    let output = fixture.zeroshot(&["memory", "init", "--directory", folder]);

    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    let report: Value = serde_json::from_slice(&output.stdout).assert_value();
    let ids = |list: &str| -> Vec<String> {
        let runs = report[list].as_array().assert_value().iter();
        runs.map(|run| run["run_id"].as_str().assert_value().to_owned())
            .collect()
    };
    assert_eq!(ids("runs"), [normal]);
    assert_eq!(ids("excluded"), [kept.text("runId"), removed.text("runId")]);
    for run in report["excluded"].as_array().assert_value() {
        assert_eq!(run["reason"], "benchmark runs are not learned from");
    }
}
