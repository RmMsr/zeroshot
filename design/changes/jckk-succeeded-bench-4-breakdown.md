---
started_at: 2026-12-26T15:20:00Z
updated_at: 2026-12-27T02:53:58Z
issue_url:
requested_reviews:
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2b4ea-5e1d-7b13-94b2-3eba6dd3048a
runner_attempts: 3
runner_seconds: 31236
runner_stats:
---
Benchmark samples break down time, usage and cost (4/7)

A sample's totals do not show where time and tokens go, which is what tuning a graph or runtime plan needs. See the Benchmarking criteria of the Solution Intent Record.

- Wall time is split into agent time, tool time and waiting time. A part a harness does not report is recorded as unknown, never as zero.
- Each sample records per node: executions, retries, loop iterations, time and token usage. The node values add up to the run totals.
- Cost is recorded when the harness reports it, in total and per node. Otherwise it is absent; it is never estimated.
- Tests cover a graph with a retry loop and a harness that reports no time split.

<!-- intent-factory:runner-feedback -->
## Runner feedback

- Unexpected errors: 15 native tests (6 engine unit tests, 9 in `native_v2_cli_local`) failed in the acceptance run only because `steer` is refused inside a Zeroshot node. They need a rerun outside a run. The change does not touch steering.
- Unverified: 3 of 192 `npm test` tests failed because `jq` is not installed on the runner.
- Acknowledged rule violation: commitlint rejects the commit type `change`, which the factory prescribes. The PR policy workflow runs only for pull requests to `main`.
