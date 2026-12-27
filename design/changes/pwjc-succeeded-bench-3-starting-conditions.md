---
started_at: 2026-12-26T13:56:08Z
updated_at: 2026-12-27T09:53:26Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/3
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2b6bf-c88d-74a1-98dd-6d3d30597201
runner_attempts: 5
runner_seconds: 47802
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 716, output: 397996, cache_read: 36037825, cache_creation: 4890812, incomplete: true}
  attempts:
    - {seconds: 5028, tokens: {input: 93, output: 79745, cache_read: 9427412, cache_creation: 505210}}
    - {seconds: 16619, after: force_stopped, tokens: {input: 208, output: 93568, cache_read: 10414930, cache_creation: 1273244}}
    - {seconds: 19996, tokens: {input: 250, output: 134260, cache_read: 8916169, cache_creation: 1749102}}
    - {seconds: 3301, after: conflicts with with-intent-factory, tokens: unknown}
    - {seconds: 2858, after: stopped by user, tokens: {input: 165, output: 90423, cache_read: 7279314, cache_creation: 1363256}}
---
Benchmark samples record their starting conditions (3/7)

A sample says how a run went, but not under which conditions, so a difference between two samples cannot be attributed. Nodes of one graph can run on different harnesses, so the conditions are recorded per node. See the Benchmarking criteria of the Solution Intent Record.

- Each sample records for the run: Zeroshot version, target, size, the graph and the runtime plan in full and as digest, and the Active Memory state (enabled scopes and the identity of the lessons snapshot the run read).
- Each sample records per agent node: harness, harness version, provider, model and effort.
- Each sample describes the host: operating system, CPU model, core count, memory and a stable host identifier that does not reveal the host name.
- Each sample carries a fingerprint: a digest over the run and node conditions, without host description, tags and times. Two runs under equal conditions have the same fingerprint.
- A condition that cannot be determined, such as a harness version, is recorded as unknown and does not fail the run.
