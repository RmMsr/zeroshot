---
started_at: 2026-12-25T00:48:26Z
updated_at: 2026-12-25T19:51:13Z
issue_url:
requested_reviews: full
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2aea6-462f-7e53-aa29-e9cd2d76c323
runner_attempts: 11
runner_seconds: 30537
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

- Acknowledged rule violation: the required `change(ifc:p8py): ` title prefix and the commit subjects use the type `change`, which commitlint rejects under the repository's Conventional Commits rule. An upstream pull request needs another title.
- Unexpected errors: six local steering tests of `native_v2_cli` failed inside the Zeroshot node (reported error: `node messages require an authorized --network`). The branch does not change steering code; the cause is not proven for all six, so rerun them outside a run.
- Unverified: three `npm test` cases failed with `jq: command not found`. The full `cargo test --workspace` was not run.
