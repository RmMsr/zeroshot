---
started_at: 2026-12-30T18:56:16Z
updated_at: 2026-12-30T19:26:45Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/9
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2c84f-753e-7e52-9036-74d831c95ac0
runner_attempts: 1
runner_seconds: 1829
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 272, output: 143305, cache_read: 11941064, cache_creation: 2153239}
  attempts:
    - {seconds: 1829, tokens: {input: 272, output: 143305, cache_read: 11941064, cache_creation: 2153239}}
---
Benchmark comparison output is JSON by default and readable on request

`zeroshot bench compare` currently defaults to human-readable text and uses `--json` to select machine-readable output. Make JSON the default and add an explicit readable-output option. See the Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench compare SCENARIO` prints one JSON document with exact values by default.
- `zeroshot bench compare SCENARIO --as-text` prints the human-readable comparison.
- The existing `--json` option remains an explicit way to request JSON; `--json` and `--as-text` are mutually exclusive.
- CLI help, generated CLI references, benchmarking documentation, and parser and end-to-end tests cover both output modes.
