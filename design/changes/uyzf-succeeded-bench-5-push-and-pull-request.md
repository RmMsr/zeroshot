---
started_at: 2026-12-27T06:32:13Z
updated_at: 2026-12-27T11:40:39Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/5
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2b6f5-a40e-74a1-9d16-17b8b4d61b0a
runner_attempts: 2
runner_seconds: 14928
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 324, output: 157782, cache_read: 17558874, cache_creation: 2201655, incomplete: true}
  attempts:
    - {seconds: 9167, tokens: unknown}
    - {seconds: 5761, after: stopped by user, tokens: {input: 324, output: 157782, cache_read: 17558874, cache_creation: 2201655}}
---
Benchmark runs push their branch or open a pull request only on request (5/7)

A benchmark's result stays on a local branch. Some analysis and graders, such as CI, need it on the forge. See the Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench run --push` pushes the benchmark branch after the run.
- `zeroshot bench run --allow-pr` also opens a draft pull request that is marked as a benchmark in its title. Its base is a pushed branch `zeroshot-bench/SCENARIO/base` at the scenario's start commit, never the default branch.
- Without these options nothing leaves the machine.
- The sample records the delivery level (local, pushed or pull request), the remote branch and the pull request link. Time spent on pushing and the pull request is recorded as its own part of the wall time.
- The delivery level is part of the sample's starting conditions and fingerprint.

<!-- intent-factory:runner-feedback -->
## Runner feedback

Edge case (non-blocking, from code review): benchmark delivery uses the upstream remote's fetch URL, so a separate `pushurl`, `branch.*.pushRemote` or `remote.pushDefault` is ignored. The guide names the upstream remote as the destination but does not mention these settings.
