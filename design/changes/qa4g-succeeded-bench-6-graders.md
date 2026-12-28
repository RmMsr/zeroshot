---
started_at: 2026-12-28T09:35:31Z
updated_at: 2026-12-28T16:41:41Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/6
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2bd53-f713-7a73-bf81-e1d8cbdd58fa
runner_attempts: 2
runner_seconds: 25518
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 224, output: 136383, cache_read: 13996176, cache_creation: 2053390, incomplete: true}
  attempts:
    - {seconds: 22140, tokens: unknown}
    - {seconds: 3378, after: stopped by user, tokens: {input: 224, output: 136383, cache_read: 13996176, cache_creation: 2053390}}
---
Benchmark samples can be graded by a check command or a review (6/7)

Time and tokens alone reward cheap, poor results. A grader adds a quality signal, but a review grader changes with its own runtime, so its configuration is kept apart from the benchmarked run and made transparent. See the Benchmarking criteria of the Solution Intent Record.

- A scenario may name a check command. It runs after the benchmark in a clean checkout of the result, and the sample records pass or fail with the exit code.
- A scenario may name a review grader with its own graph and runtime plan, independent of the benchmarked run. The sample records the number of high, medium and low findings.
- Each grading records the grader's full configuration and resolved versions, in the shape of the starting conditions, and its own time and token usage. Grader time and tokens are never part of the sample's measurements.
- `zeroshot bench grade SAMPLE` grades an existing sample from its stored patch. `--grader FILE` uses another grader configuration and `--like OTHER-SAMPLE` the one recorded with another sample; the output names every part of that configuration that could not be matched exactly.
- A grading is added to the sample. Earlier gradings stay.
- A scenario without a grader gives samples with the run outcome only.

<!-- intent-factory:runner-feedback -->
## Runner feedback

Unexpected errors during acceptance: native_v2_cli_portable startup::busy_workspace_refusal_removes_only_the_new_run_directory failed once with "The database file is locked" while four shards ran in parallel; run alone it passed in all three finished runs. Six steering tests in native_v2_cli::local::inspection failed inside a Zeroshot run, in code the change does not touch; they should be rerun outside a run.
