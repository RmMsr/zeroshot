//! What stdout tells while `bench run` works.
use std::path::PathBuf;

use openengine_cluster_testkit::assertions::AssertValue;
use serde_json::{Value, json};

use super::fixture::{Fixture, Stored};
use super::grading::reviewed;

/// The lines after the start of `stage` and before that of the next one.
fn lines_of<'a>(stored: &'a Stored, stage: &str) -> &'a [Value] {
    let starts = |line: &Value| line["event"] == "stage_started";
    let started = |line: &Value| starts(line) && line["stage"] == stage;
    let events = &stored.events;
    let first = events.iter().position(started).assert_value_with(stage) + 1;
    let length = events[first..].iter().take_while(|line| !starts(line));
    &events[first..first + length.count()]
}

/// The lines are those of one complete run, each with `label`. Answers with the run's ID.
fn assert_one_run<'a>(lines: &'a [Value], label: &Value) -> &'a Value {
    let (receipt, events) = lines.split_first().assert_value();
    let run = &receipt["runId"];
    assert!(run.is_string(), "{receipt}");
    let mut expected = json!({"runId": run});
    if !label.is_null() {
        expected["stage"] = label.clone();
    }
    assert_eq!(*receipt, expected);
    for event in events {
        assert_eq!(event["runId"], *run, "{event}");
        assert_eq!(event["stage"], *label, "{event}");
        assert!(event["cursor"].is_string(), "{event}");
    }
    let (last, earlier) = events.split_last().assert_value();
    assert_eq!(last["status"]["phase"], "finished", "{last}");
    let finished = |event: &&Value| event["status"]["phase"] == "finished";
    assert_eq!(earlier.iter().find(finished), None);
    run
}

#[test]
fn the_runs_of_all_stages_can_be_followed_and_told_apart() {
    let fixture = Fixture::new();
    reviewed(&fixture);

    let stored = fixture.sampled(&["--warmup"]);

    assert_eq!(
        stored.stages(),
        [
            &json!({"event": "stage_started", "stage": "warmup"}),
            &json!({"event": "stage_started", "stage": "measured"}),
            &json!({"event": "stage_started", "stage": "grading", "sampleId": stored.text("id")}),
        ]
    );
    let measured = lines_of(&stored, "measured");
    let warmup = assert_one_run(lines_of(&stored, "warmup"), &json!("warmup"));
    let run = assert_one_run(measured, &Value::Null);
    let grader = assert_one_run(lines_of(&stored, "grading"), &json!("grading"));
    assert_eq!(*run, stored.sample["runId"]);
    assert_eq!(*grader, stored.sample["gradings"][0]["runId"]);
    assert_ne!(warmup, run);
    assert_ne!(warmup, grader);
    assert!(
        measured.iter().all(|line| line.get("stage").is_none()),
        "{measured:?}"
    );
    assert_eq!(stored.errors, "");

    // Nobody can tell the events of the measured run from those of any other run.
    let watched = fixture.zeroshot(&["watch", stored.text("runId")]);
    let watched = super::fixture::lines(&watched);
    assert_eq!(comparable(&measured[1..]), comparable(&watched));
}

/// Each subscription has an ID of its own.
fn comparable(events: &[Value]) -> Vec<Value> {
    let mut events = events.to_vec();
    for event in &mut events {
        assert!(event["subscriptionId"].take().is_string(), "{event}");
    }
    events
}

#[test]
fn events_arrive_while_the_run_works() {
    let fixture = Fixture::new();
    fixture.agent(
        "touch \"$RECORD/held\"
         until [ -e \"$RECORD/released\" ]; do sleep 0.05; done",
    );
    let mut started = fixture.started(&[], "held");

    let stage = started.line();
    assert_eq!(
        stage,
        json!({"event": "stage_started", "stage": "measured"})
    );
    let run = started.line()["runId"].clone();
    let event = started.line();
    assert_eq!(event["runId"], run, "{event}");
    assert!(event["status"]["phase"].is_string(), "{event}");
    assert_eq!(fixture.stored(), Vec::<PathBuf>::new());

    std::fs::write(fixture.path("record/released"), "").assert_value();
    let output = started.finish();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_reader_that_goes_away_costs_no_sample() {
    let fixture = Fixture::new();
    reviewed(&fixture);
    fixture.agent(
        "until [ -e \"$RECORD/released\" ]; do touch \"$RECORD/held\"; sleep 0.05; done
         if test -e added.txt; then echo '{\"findings\":[]}' > \"$RECORD/answer-$TURN\"; fi
         echo done > added.txt",
    );
    let mut started = fixture.started(&[], "held");

    assert_eq!(started.line()["stage"], "measured");
    started.close_stdout();
    std::fs::write(fixture.path("record/released"), "").assert_value();
    let output = started.finish();

    assert!(!output.status.success(), "{output:?}");
    let errors = String::from_utf8(output.stderr).assert_value();
    let warning = "could not write to stdout";
    assert_eq!(errors.matches(warning).count(), 1, "{errors}");
    let [folder] = fixture.stored().try_into().assert_value();
    let sample = std::fs::read(folder.join("sample.json")).assert_value();
    let sample: Value = serde_json::from_slice(&sample).assert_value();
    assert_eq!(sample["outcome"]["status"], "succeeded", "{sample}");
    let branch = sample["branch"].as_str().assert_value();
    assert_eq!(fixture.result_branches(), [branch]);
    let result = json!({"status": "reviewed", "high": 0, "medium": 0, "low": 0});
    assert_eq!(sample["gradings"][0]["result"], result, "{sample}");
    assert_eq!(fixture.checkouts(), Vec::<PathBuf>::new());
    fixture.assert_no_process_left();
}
