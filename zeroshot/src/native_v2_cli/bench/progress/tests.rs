//! The lines of the stream, and a stdout that cannot be written.
use openengine_cluster_testkit::assertions::{AssertError as _, AssertValue as _};
use serde_json::{Value, json};

use super::super::test_support::{Answer, Closed, RUN};
use super::*;
use crate::native_v2_cli::execution::write_json;

fn receipt() -> RunSubmitResult {
    serde_json::from_value(json!({"runId": RUN})).assert_value()
}

fn lines(written: &[u8]) -> Vec<Value> {
    let text = std::str::from_utf8(written).assert_value();
    assert!(text.ends_with('\n'), "{text}");
    text.lines()
        .map(|line| serde_json::from_str(line).assert_value())
        .collect()
}

#[test]
fn every_stage_says_what_it_works_on() {
    let mut written = Vec::new();
    let mut progress = Progress::stream(&mut written);
    let sample_id = "sample";
    progress.started(&Stage::Warmup);
    progress.started(&Stage::Measured);
    progress.started(&Stage::Delivery {
        sample_id,
        branch: "zeroshot-bench/fix/sample",
        remote: "https://git.example.invalid/acme/widgets.git",
    });
    progress.started(&Stage::Grading { sample_id });

    assert_eq!(
        lines(&written),
        [
            json!({"event": "stage_started", "stage": "warmup"}),
            json!({"event": "stage_started", "stage": "measured"}),
            json!({"event": "stage_started", "stage": "delivery", "sampleId": sample_id,
                "branch": "zeroshot-bench/fix/sample",
                "remote": "https://git.example.invalid/acme/widgets.git"}),
            json!({"event": "stage_started", "stage": "grading", "sampleId": sample_id}),
        ]
    );
}

#[test]
fn only_the_lines_of_other_runs_name_their_stage() {
    let event = Answer::succeeded().event();
    let mut plain = Vec::new();
    write_json(&mut plain, &receipt()).assert_value();
    write_json(&mut plain, &event).assert_value();
    for (stage, label) in [
        (Stage::Warmup, Some("warmup")),
        (Stage::Measured, None),
        (Stage::Grading { sample_id: "id" }, Some("grading")),
    ] {
        let mut written = Vec::new();
        let mut progress = Progress::stream(&mut written);
        progress.started(&stage);
        progress.submitted(&receipt());
        progress.event(&event);

        let own = written.split_inclusive(|byte| *byte == b'\n').skip(1);
        let own = own.collect::<Vec<_>>().concat();
        let Some(label) = label else {
            // Byte for byte what `zeroshot run` writes.
            assert_eq!(own, plain);
            continue;
        };
        let mut expected = lines(&plain);
        for line in &mut expected {
            line["stage"] = json!(label);
        }
        assert_eq!(lines(&own), expected);
    }
}

#[test]
fn the_first_write_error_ends_writing_and_then_the_command() {
    let mut closed = Closed::default();
    let mut progress = Progress::stream(&mut closed);
    progress.started(&Stage::Measured);
    progress.submitted(&receipt());
    progress.sample(Path::new("folder"), &Value::Null);

    // A problem of the benchmark itself is not replaced.
    let problem = NativeV2CliError::Local("not graded".to_owned());
    let error = progress.finish::<()>(Err(problem)).assert_error();
    assert!(error.to_string().contains("not graded"), "{error}");
    let error = progress.finish(Ok(())).assert_error().to_string();
    assert!(error.contains("nobody reads"), "{error}");
    assert!(error.contains("the sample is stored in folder"), "{error}");
    assert_eq!(closed.attempts, 1);
}

/// Takes every line, and tells only when it is flushed that nobody reads them.
#[derive(Default)]
struct LateFailure {
    flushes: usize,
}

impl Write for LateFailure {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.flushes += 1;
        Err(std::io::Error::other("nobody reads"))
    }
}

#[test]
fn an_error_that_shows_only_at_the_final_flush_ends_the_command() {
    let mut output = LateFailure::default();
    let mut progress = Progress::stream(&mut output);
    progress.started(&Stage::Measured);
    progress.sample(Path::new("folder"), &Value::Null);

    let error = progress.finish(Ok(())).assert_error().to_string();

    assert!(error.contains("nobody reads"), "{error}");
    assert!(error.contains("the sample is stored in folder"), "{error}");
    assert_eq!(output.flushes, 1);
}

#[test]
fn a_failed_benchmark_flushes_its_lines_too() {
    let mut output = LateFailure::default();
    let mut progress = Progress::stream(&mut output);
    progress.started(&Stage::Measured);

    let problem = NativeV2CliError::Local("not graded".to_owned());
    let error = progress.finish::<()>(Err(problem)).assert_error();

    assert!(error.to_string().contains("not graded"), "{error}");
    assert_eq!(output.flushes, 1);
}

#[test]
fn text_never_fails() {
    let mut progress = Progress::text();
    progress.started(&Stage::Grading { sample_id: "id" });
    progress.submitted(&receipt());
    progress.event(&Answer::succeeded().event());
    progress.incomplete(&RunId::new(RUN), None);
    progress.finish(Ok(())).assert_value();
}
