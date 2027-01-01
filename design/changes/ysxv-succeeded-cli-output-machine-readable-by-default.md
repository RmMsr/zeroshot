---
started_at: 2027-01-01T02:01:19Z
updated_at: 2027-01-01T02:34:22Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/16
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2cefa-f4e5-78a3-9039-adb0216a85a2
runner_attempts: 1
runner_seconds: 1983
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 177, output: 142244, cache_read: 10508317, cache_creation: 1993818}
  attempts:
    - {seconds: 1983, tokens: {input: 177, output: 142244, cache_read: 10508317, cache_creation: 1993818}}
---
Benchmark history and comparison print JSON by default, without a `--json` option

`zeroshot bench history` prints text by default and needs `--json` for machine-readable output, although agents are its primary users. `zeroshot bench compare` already prints JSON by default, which leaves its `--json` option without effect. Benchmarking is a beta feature, so removing the option without a deprecation period is fine. See the general principles of the Solution Intent Record.

- `zeroshot bench history SCENARIO` prints one JSON document with exact values by default.
- `zeroshot bench history SCENARIO --as-text` prints the human-readable history.
- `zeroshot bench history` and `zeroshot bench compare` no longer have a `--json` option and reject it as an unknown argument.
- The output of `zeroshot bench compare`, with and without `--as-text`, does not change.
- The output and options of commands outside `zeroshot bench` do not change.
- CLI help, generated CLI references and the benchmarking guide describe both output modes without `--json`, and parser and end-to-end tests cover them.
- The delivery is marked as a breaking change.
