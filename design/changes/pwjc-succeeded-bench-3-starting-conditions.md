---
started_at: 2026-12-26T13:56:08Z
updated_at: 2026-12-27T14:11:29Z
issue_url:
requested_reviews:
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2b7ab-37c9-7200-b39e-5133ab28b556
runner_attempts: 7
runner_seconds: 54013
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

Unexpected errors and unverified edge cases at acceptance (03c52f075): the macOS and Windows host code was not run; CI ("Hosted Runs v5") must pass on both before merging and has to be started by workflow_dispatch. Three of 192 npm tests failed because `jq` is not installed on the runner. 15 native steering and process authority tests cannot pass inside a Zeroshot node and need a rerun outside a run.
