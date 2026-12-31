---
started_at: 2026-12-30T21:21:26Z
updated_at: 2026-12-31T02:49:42Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/10
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2c9df-f85c-79d0-a762-87ea308e1c48
runner_attempts: 5
runner_seconds: 19656
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 10197, output: 1072090, cache_read: 105037158, cache_creation: 13024308}
  attempts:
    - {seconds: 5953, tokens: {input: 8867, output: 262887, cache_read: 33643414, cache_creation: 3069978}}
    - {seconds: 4926, tokens: {input: 636, output: 365157, cache_read: 26862459, cache_creation: 4321324}}
    - {seconds: 3198, after: "review findings: 2 high, 12 medium", tokens: {input: 233, output: 144252, cache_read: 17865230, cache_creation: 1752121}}
    - {seconds: 3420, tokens: {input: 208, output: 130843, cache_read: 10973651, cache_creation: 1436225}}
    - {seconds: 2159, after: "review findings: 0 high, 5 medium", tokens: {input: 253, output: 168951, cache_read: 15692404, cache_creation: 2444660}}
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

Unexpected errors and edge cases:

- Review found cases where a resolved model looked certain although it was not: malformed, oversized or unclosed Hermes bridges, and Copilot `session.send` calls that were cancelled or got no reply. Both now make the models unknown.
- Bench history mishandled mixes of absent, unknown and not reached samples, and equal fingerprints hid a possible model change. Both are fixed and tested.
- Six engine tests in `native_v2_cli::local::inspection` (`steer_and_suspend_leave_a_lost_run_as_recorded` and five `steer_tests` cases) failed during acceptance. They are known to fail inside a Zeroshot node and this change does not touch steering; they still need a rerun outside a run.
- Not checked on the final commit: macOS and Windows builds, and any real harness with a live model.
