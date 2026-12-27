---
started_at: 2026-12-26T15:20:00Z
updated_at: 2026-12-27T02:53:58Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/4
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2b4ea-5e1d-7b13-94b2-3eba6dd3048a
runner_attempts: 3
runner_seconds: 31236
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 9389, output: 976013, cache_read: 111494210, cache_creation: 10002510}
  attempts:
    - {seconds: 16771, tokens: {input: 6596, output: 340872, cache_read: 41826765, cache_creation: 2992220}}
    - {seconds: 6010, tokens: {input: 660, output: 404376, cache_read: 32812802, cache_creation: 4657076}}
    - {seconds: 8455, after: "review findings: 0 high, 9 medium", tokens: {input: 2133, output: 230765, cache_read: 36854643, cache_creation: 2353214}}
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
