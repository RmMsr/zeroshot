---
started_at: 2026-12-30T21:21:26Z
updated_at: 2026-12-31T01:07:29Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/10
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2c97a-a73e-7b53-9fbc-6e719d10e831
runner_attempts: 3
runner_seconds: 13545
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 9736, output: 772296, cache_read: 78371103, cache_creation: 9143423}
  attempts:
    - {seconds: 5953, tokens: {input: 8867, output: 262887, cache_read: 33643414, cache_creation: 3069978}}
    - {seconds: 4926, tokens: {input: 636, output: 365157, cache_read: 26862459, cache_creation: 4321324}}
    - {seconds: 2666, after: "review findings: 2 high, 12 medium", tokens: {input: 233, output: 144252, cache_read: 17865230, cache_creation: 1752121}}
---
Benchmark samples record the model that really ran (1/2)

A runtime plan can name a model alias such as `default`. The sample records only that alias, so when the harness resolves it to another model, old and new samples have the same fingerprint and compare as equal. See the Benchmarking criteria of the Solution Intent Record.

- Each sample records per agent node the model that the harness reported for the node's own agent, next to the requested model. Models used only by subagents or helper calls of the harness do not count.
- If the executions of one node ran on several models, all of them are recorded.
- The resolved model is part of the starting conditions and the fingerprint. `bench compare`, `bench history` and the comparison of a repeated grading name it when it differs.
- When a harness does not report its model, the resolved model is unknown. The requested model is never recorded in its place, and the run does not fail.
- Samples and gradings stored before this change stay readable and keep their stored fingerprint. Their resolved model is unknown.
- The benchmarking guide describes the resolved model and names the harnesses that report it.
- Tests cover an alias that resolves to different models in two samples, a node that ran on two models, a harness that reports no model and a sample stored without the field.

<!-- intent-factory:runner-feedback -->
## Runner feedback

Unexpected errors during validation of commit 9406cc526:

- The acceptance check lost the results of its first `native_v2_cli_bench_run` attempt because its scratch folder under /var/tmp was emptied from outside while the tests ran. The rerun in new folders passed (56 and 55 tests).
- The code check removed its temporary folders with the pattern `/var/tmp/h2jpv.*`. The pattern matched four folders although it had knowingly created only three, and it did not look at their contents first, so it may have deleted temporary files of another process. `/var/tmp/h2jpv.9oVW` could not be removed completely. Whether this caused the lost results above is not established.
