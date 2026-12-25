---
started_at: 2026-12-25T00:48:26Z
updated_at: 2026-12-25T18:17:31Z
issue_url:
requested_reviews: full
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2ae51-21f0-7a53-850b-396bbca36f72
runner_attempts: 8
runner_seconds: 24934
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

- Unexpected errors: three engine unit tests failed at first under the run's own TMPDIR and passed with a TMPDIR outside the run's state folder. Three npm tests (two in greptile-gate, one in docs-agent-contract) failed with "jq: command not found" and remain unverified.
- Acknowledged rule violation: commitlint rejects the factory's prescribed `change` commit type and title prefix, so the upstream Conventional Commits check may refuse the delivery.
