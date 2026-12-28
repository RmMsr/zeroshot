---
started_at: 2026-12-28T09:35:31Z
updated_at: 2026-12-28T19:21:34Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/6
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2bdc9-697d-7c60-8139-9e57468f3fc6
runner_attempts: 4
runner_seconds: 35091
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 7311, output: 731396, cache_read: 62682967, cache_creation: 9430564, incomplete: true}
  attempts:
    - {seconds: 22140, tokens: unknown}
    - {seconds: 4010, after: stopped by user, tokens: {input: 224, output: 136383, cache_read: 13996176, cache_creation: 2053390}}
    - {seconds: 3666, tokens: {input: 500, output: 382733, cache_read: 22491032, cache_creation: 4703342}}
    - {seconds: 5275, after: "review findings: 0 high, 7 medium", tokens: {input: 6587, output: 212280, cache_read: 26195759, cache_creation: 2673832}}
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

Edge case, not blocking: in a partial clone, looking up a `headCommit` that was deleted locally lets Git try a lazy fetch, because `bench/git.rs` does not set `GIT_NO_LAZY_FETCH`. The lookup still ended as `missing` in a trial, but the guide says that `bench grade` contacts no remote itself.
