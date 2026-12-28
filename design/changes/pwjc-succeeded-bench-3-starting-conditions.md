---
started_at: 2026-12-26T13:56:08Z
updated_at: 2026-12-28T13:56:36Z
issue_url:
requested_reviews:
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2bcc7-c2e7-7e62-ae2f-13f0e31bc5d7
runner_attempts: 11
runner_seconds: 126930
runner_stats:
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
