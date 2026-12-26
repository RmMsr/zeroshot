---
started_at: 2026-12-25T22:16:36Z
updated_at: 2026-12-26T13:12:16Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/2
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2b211-2aed-76e2-9718-53065006ff5c
runner_attempts: 5
runner_seconds: 53686
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 12242, output: 1253986, cache_read: 113065937, cache_creation: 12200744}
  attempts:
    - {seconds: 27592, tokens: {input: 10947, output: 372216, cache_read: 39807530, cache_creation: 2936168}}
    - {seconds: 6236, tokens: {input: 550, output: 415870, cache_read: 23468498, cache_creation: 4368179}}
    - {seconds: 10125, after: "review findings: 0 high, 9 medium", tokens: {input: 304, output: 204116, cache_read: 27170130, cache_creation: 1990979}}
    - {seconds: 2792, tokens: {input: 192, output: 139763, cache_read: 9625573, cache_creation: 1403845}}
    - {seconds: 6941, after: "review findings: 1 high, 1 medium", tokens: {input: 249, output: 122021, cache_read: 12994206, cache_creation: 1501573}}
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

Edge cases reported by the reviews, none blocking:
- A repository the agent force-adds inside a Git-ignored folder (`git add -f cache/n`) is left out of the result without a message.
- A populated submodule moved with plain `mv` is recorded as ordinary files. Nothing is lost, but the guide's sentence about moved submodules is slightly too broad.
- From code reading, not tested: if the agent moves a submodule, commits in it and stages the new link, its files are kept as ordinary files but the submodule's own history is not.
