---
started_at: 2026-12-26T13:56:08Z
updated_at: 2026-12-28T13:56:36Z
issue_url:
requested_reviews: full # full, code-quality, end-to-end or none; empty takes the configured default
merge_url: https://github.com/RmMsr/zeroshot/pull/3
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2bcc7-c2e7-7e62-ae2f-13f0e31bc5d7
runner_attempts: 11
runner_seconds: 126930
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 2002, output: 1124679, cache_read: 97489857, cache_creation: 14940483, incomplete: true}
  attempts:
    - {seconds: 5028, tokens: {input: 93, output: 79745, cache_read: 9427412, cache_creation: 505210}}
    - {seconds: 16619, after: force_stopped, tokens: {input: 208, output: 93568, cache_read: 10414930, cache_creation: 1273244}}
    - {seconds: 19996, tokens: {input: 250, output: 134260, cache_read: 8916169, cache_creation: 1749102}}
    - {seconds: 3301, after: conflicts with with-intent-factory, tokens: unknown}
    - {seconds: 3272, after: stopped by user, tokens: {input: 165, output: 90423, cache_read: 7279314, cache_creation: 1363256}}
    - {seconds: 2884, tokens: {input: 396, output: 212900, cache_read: 15456954, cache_creation: 2924784}}
    - {seconds: 3608, after: "review findings: 0 high, 3 medium", tokens: {input: 213, output: 123456, cache_read: 10893872, cache_creation: 1709665}}
    - {seconds: 1720, tokens: {input: 117, output: 68341, cache_read: 3826544, cache_creation: 1035971}}
    - {seconds: 12584, after: "review findings: 0 high, 2 medium", tokens: {input: 350, output: 201313, cache_read: 20455219, cache_creation: 2523001}}
    - {seconds: 55253, tokens: {input: 0, output: 0, cache_read: 0, cache_creation: 0, incomplete: true}}
    - {seconds: 2665, after: resume requested, tokens: {input: 210, output: 120673, cache_read: 10819443, cache_creation: 1856250}}
---
Benchmark samples record their starting conditions (3/7)

A sample says how a run went, but not under which conditions, so a difference between two samples cannot be attributed. Nodes of one graph can run on different harnesses, so the conditions are recorded per node. See the Benchmarking criteria of the Solution Intent Record.

- Each sample records for the run: Zeroshot version, target, size, the graph and the runtime plan in full and as digest, and the Active Memory state (enabled scopes and the identity of the lessons snapshot the run read).
- Each sample records per agent node: harness, harness version, provider, model and effort.
- Each sample describes the host: operating system, CPU model, core count, memory and a stable host identifier that does not reveal the host name.
- Each sample carries a fingerprint: a digest over the run and node conditions, without host description, tags and times. Two runs under equal conditions have the same fingerprint.
- A condition that cannot be determined, such as a harness version, is recorded as unknown and does not fail the run.

<!-- intent-factory:runner-feedback -->
## Runner feedback

Unexpected errors: in CI run 52151916052 the Target image job failed in the "Smoke embedded UI and target restart" step (attributed to a smoke-test timeout in code this change does not touch; not investigated by the reviewers), and the macOS job was cancelled. The macOS host description (bench/host/macos.rs) was therefore never linked or run; Hosted Runs v5 on macos-latest should pass before merging.
