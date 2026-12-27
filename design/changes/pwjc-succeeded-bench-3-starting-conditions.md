---
started_at: 2026-12-26T13:56:08Z
updated_at: 2026-12-27T19:39:29Z
issue_url:
requested_reviews:
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2b8bc-3107-74a3-9f23-5c579ccac5d7
runner_attempts: 9
runner_seconds: 61132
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

Unexpected errors: in CI run 52151916052 (on 632b9c3ad) both attempts of the macOS job were cancelled without running a step because no hosted runner was acquired, so bench/host/macos.rs has never been linked or run on macOS. The Target image job failed in the same run after an environment smoke test timeout; the reviews did not confirm its cause. No CI run covers the later F17 fix (2ea8f7fd1) yet. Hosted Runs v5 must pass on macos-latest before merging.
