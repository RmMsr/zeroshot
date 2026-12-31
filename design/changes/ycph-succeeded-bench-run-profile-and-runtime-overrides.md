---
started_at: 2026-12-31T18:04:32Z
updated_at: 2026-12-31T18:48:07Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/14
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2cd46-71ab-7a72-9ec3-359403c07458
runner_attempts: 1
runner_seconds: 2615
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 293, output: 224062, cache_read: 23748769, cache_creation: 2599645}
  attempts:
    - {seconds: 2615, tokens: {input: 293, output: 224062, cache_read: 23748769, cache_creation: 2599645}}
---
Benchmark runs can override the profile and runtime for experiments

Benchmark experiments commonly change the selected profile or apply one agent runtime across all agent nodes. `zeroshot bench run` should support these overrides without editing the scenario. See the Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench run SCENARIO --profile NAME` uses a named local profile for the measured run.
- `zeroshot bench run SCENARIO --uniform-runtime-config FILE` expands one agent configuration, including harness, provider, model and effort, across every agent node.
- `zeroshot bench run SCENARIO --runtime-config FILE` accepts an exact runtime plan when nodes need different lanes, models, efforts or session scopes.
- The CLI documents and tests precedence and conflict rules between these options and the scenario's `graph`, `profile` and `runtimePlan` fields; ambiguous combinations are rejected.
