---
started_at: 2026-12-25T22:16:36Z
updated_at: 2026-12-26T09:52:40Z
issue_url:
requested_reviews:
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2b14b-9892-7872-993c-68a0e95e1bbc
runner_attempts: 3
runner_seconds: 41740
runner_stats:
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

- Drift between the docs (review finding F54, optional, still open): the benchmark guide says one sample says little and advises several runs, while the Solution Intent Record says a single sample must already be useful and repetition is never required.
- Unexpected errors: 6 engine and 9 native_v2_cli_local steering and authority tests fail when run inside a Zeroshot node, because the CLI refuses `steer` there. Commit 3e74d36f records the same failures on the target revision. They need a rerun outside a run.
