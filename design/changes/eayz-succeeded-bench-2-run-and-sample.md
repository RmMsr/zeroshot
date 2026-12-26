---
started_at: 2026-12-25T22:16:36Z
updated_at: 2026-12-26T01:59:22Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/2
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2af47-0ecb-7172-beef-b1bce600e160
runner_attempts: 1
runner_seconds: 13366
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 10947, output: 372216, cache_read: 39807530, cache_creation: 2936168}
  attempts:
    - {seconds: 13366, tokens: {input: 10947, output: 372216, cache_read: 39807530, cache_creation: 2936168}}
---
`zeroshot bench run` runs a scenario and stores a sample (2/7)

A scenario can be described but not measured yet. See the Benchmarking flow and criteria of the Solution Intent Record.

- `zeroshot bench run SCENARIO` runs the scenario's input through its graph in a separate checkout at the start commit. The user's working tree, index and current branch stay untouched.
- The checkout the run works in contains neither the reference commit nor any later history.
- The resulting change is committed to a local branch `zeroshot-bench/SCENARIO/SAMPLE-ID`. Nothing is pushed and no pull request is opened.
- Active Memory is read as in a normal run, and the stored lessons are unchanged afterwards.
- One sample record is stored per run outside the repository, in a versioned format: scenario name and digest, start time, role, experiment name, tags, terminal outcome with stop reason, wall time, token usage with its completeness flag, total retries over all loops, run id, branch name and head commit. A copy of the resulting patch is stored with it.
- A failed run stores a sample with its failure; it is not dropped.
- Without options the sample has the role baseline. `--experiment "NAME"` makes it an experiment sample with that name. `--tag KEY=VALUE` can be repeated.
- `--warmup` runs the scenario once before the measured run and discards that result. It is off by default.
- Tests cover a succeeded run, a failed run and unchanged Active Memory.

<!-- intent-factory:runner-feedback -->
## Runner feedback

Edge case (from code reading, not reproduced): if an agent leaves a nested Git repository with commits in the benchmark checkout, `git add --all` records only a gitlink, so its files are missing from the result branch and patch and the checkout is removed. docs/guides/benchmarking.md does not mention this.
Unexpected error: the 15 steering tests could not be verified inside the run, because the CLI refuses `steer` inside a Zeroshot node (`node messages require an authorized --network`). The change does not touch steering; rerun them outside a run.
