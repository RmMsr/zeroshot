---
started_at: 2026-12-26T15:20:00Z
updated_at: 2026-12-27T05:21:59Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/4
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2b5a1-78b7-7f03-b7d9-e4a75577a989
runner_attempts: 5
runner_seconds: 40079
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 9875, output: 1298893, cache_read: 145001120, cache_creation: 13774000}
  attempts:
    - {seconds: 16771, tokens: {input: 6596, output: 340872, cache_read: 41826765, cache_creation: 2992220}}
    - {seconds: 6010, tokens: {input: 660, output: 404376, cache_read: 32812802, cache_creation: 4657076}}
    - {seconds: 9621, after: "review findings: 0 high, 9 medium", tokens: {input: 2133, output: 230765, cache_read: 36854643, cache_creation: 2353214}}
    - {seconds: 2342, tokens: {input: 195, output: 136599, cache_read: 11252193, cache_creation: 1550226}}
    - {seconds: 5335, after: "review findings: 0 high, 3 medium", tokens: {input: 291, output: 186281, cache_read: 22254717, cache_creation: 2221264}}
---
Benchmark samples break down time, usage and cost (4/7)

A sample's totals do not show where time and tokens go, which is what tuning a graph or runtime plan needs. See the Benchmarking criteria of the Solution Intent Record.

- Wall time is split into agent time, tool time and waiting time. A part a harness does not report is recorded as unknown, never as zero.
- Each sample records per node: executions, retries, loop iterations, time and token usage. The node values add up to the run totals.
- Cost is recorded when the harness reports it, in total and per node. Otherwise it is absent; it is never estimated.
- Tests cover a graph with a retry loop and a harness that reports no time split.

<!-- intent-factory:runner-feedback -->
## Runner feedback

Known edge cases left open, both non-blocking: Pi's transcript reader skips malformed JSON without marking the record as lost (F34). A Claude Code version check that launched but failed before the model turn counts as an attempted launch, so the usage stays incomplete. Acknowledged rule violation: commitlint rejects the commit type `change` that the factory's title format requires.
