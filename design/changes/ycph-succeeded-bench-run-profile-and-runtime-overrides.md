---
started_at: 2026-12-31T18:04:32Z
updated_at: 2026-12-31T20:45:43Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/14
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2cdb4-3f1b-72b1-b4db-e237259ef60a
runner_attempts: 3
runner_seconds: 9638
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 946, output: 611421, cache_read: 58536753, cache_creation: 7799112}
  attempts:
    - {seconds: 3250, tokens: {input: 293, output: 224062, cache_read: 23748769, cache_creation: 2599645}}
    - {seconds: 3911, tokens: {input: 400, output: 198634, cache_read: 17985756, cache_creation: 2662234}}
    - {seconds: 2477, after: "review findings: 0 high, 3 medium", tokens: {input: 253, output: 188725, cache_read: 16802228, cache_creation: 2537233}}
---
Benchmark runs can override the profile and runtime for experiments

Benchmark experiments commonly change the selected profile or apply one agent runtime across all agent nodes. `zeroshot bench run` should support these overrides without editing the scenario. See the Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench run SCENARIO --profile NAME` uses a named local profile for the measured run.
- `zeroshot bench run SCENARIO --uniform-runtime-config FILE` expands one agent configuration, including harness, provider, model and effort, across every agent node.
- `zeroshot bench run SCENARIO --runtime-config FILE` accepts an exact runtime plan when nodes need different lanes, models, efforts or session scopes.
- The CLI documents and tests precedence and conflict rules between these options and the scenario's `graph`, `profile` and `runtimePlan` fields; ambiguous combinations are rejected.
