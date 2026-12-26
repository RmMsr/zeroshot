---
started_at: 2026-12-26T15:20:00Z
updated_at: 2026-12-26T19:52:14Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/4
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2b2f0-013c-7223-b282-59657681e7b2
runner_attempts: 1
runner_seconds: 16334
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 6596, output: 340872, cache_read: 41826765, cache_creation: 2992220}
  attempts:
    - {seconds: 16334, tokens: {input: 6596, output: 340872, cache_read: 41826765, cache_creation: 2992220}}
---
Benchmark samples break down time, usage and cost (4/7)

A sample's totals do not show where time and tokens go, which is what tuning a graph or runtime plan needs. See the Benchmarking criteria of the Solution Intent Record.

- Wall time is split into agent time, tool time and waiting time. A part a harness does not report is recorded as unknown, never as zero.
- Each sample records per node: executions, retries, loop iterations, time and token usage. The node values add up to the run totals.
- Cost is recorded when the harness reports it, in total and per node. Otherwise it is absent; it is never estimated.
- Tests cover a graph with a retry loop and a harness that reports no time split.

<!-- intent-factory:runner-feedback -->
## Runner feedback

Edge cases found in review, none blocking:
- A malformed (as opposed to oversized) JSON line from a harness does not mark tool time as unknown. If that line was a tool completion, the call counts as running until the process ends.
- In newer Hermes versions (v1.0.8, outside the verified v0.22.5), auxiliary usage bypasses the bridge's hook, so a run with an auxiliary call such as a session title would have no cost.
