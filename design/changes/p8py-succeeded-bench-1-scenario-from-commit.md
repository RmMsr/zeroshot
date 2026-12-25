---
started_at: 2026-12-25T00:48:26Z
updated_at: 2026-12-25T15:06:05Z
issue_url:
requested_reviews:
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2ad37-3c8e-74b3-857d-6d864a5a6603
runner_attempts: 5
runner_seconds: 16924
runner_stats:
---
`zeroshot bench add` creates a benchmark scenario from a historic commit (1/7)

Benchmarking needs repeatable tasks, and replaying a change the project already made is the most useful one. See the benchmark scenario in the Domain section and the Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench add --from-commit SHA [--name NAME]` writes `.zeroshot/benchmarks/NAME.json` into the checkout. It holds the repository, the commit's parent as start commit, the commit itself as reference and the run input.
- The run input comes from `--input FILE`; without it the commit message is used. For a merge commit the first parent is the start commit.
- A scenario may name a graph or profile and a runtime plan. Without them the benchmark uses what a normal run in this project would use.
- The scenario format is versioned and closed: unknown fields and a start commit that does not exist are rejected with a recovery hint.
- `zeroshot bench list` shows the scenarios of the checkout with name, start commit and validity.

<!-- intent-factory:runner-feedback -->
## Runner feedback

Unexpected errors and edge cases reported by the reviewers, none attributed to this change:
- 6 local steer/suspend unit tests fail when run inside a Zeroshot node. The reviewers attribute this to the engine refusing steering from inside a node; not confirmed by a run outside a node or on the base revision.
- 3 of 194 `npm test` tests fail on this runner, where `jq` is not installed.
- commitlint rejects the commit type `change` that the factory prescribes; the repository's PR policy applies it to pull requests to `main`.
