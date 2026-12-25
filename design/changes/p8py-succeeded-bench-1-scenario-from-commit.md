---
started_at: 2026-12-25T00:48:26Z
updated_at: 2026-12-25T18:17:31Z
issue_url:
requested_reviews: full
merge_url: https://github.com/RmMsr/zeroshot/pull/1
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2ae51-21f0-7a53-850b-396bbca36f72
runner_attempts: 8
runner_seconds: 24934
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 318760, output: 481387, cache_read: 45537609, cache_creation: 4690111, incomplete: true}
  attempts:
    - {seconds: 3, tokens: unknown}
    - {seconds: 3, after: "failed to start: could not create the run worktree .worktrees/p8py: git worktree add -b intent-factory/p8py .worktrees/p8py fork/intent-factory failed: Preparing worktree (new branch 'intent-factory/p8py') fatal: cannot lock ref 'refs/heads/intent-factory/p8py': 'refs/heads/intent-factory' exists...", tokens: unknown}
    - {seconds: 8146, after: "failed to resume: could not create the run worktree .worktrees/p8py: git worktree add -b intent-factory/p8py .worktrees/p8py fork/intent-factory failed: Preparing worktree (new branch 'intent-factory/p8py') fatal: cannot lock ref 'refs/heads/intent-factory/p8py': 'refs/heads/intent-factory' exist...", tokens: {input: 317936, output: 62016, cache_read: 9938308, cache_creation: 0}}
    - {seconds: 12, after: stopped by user, tokens: unknown}
    - {seconds: 9103, after: stopped by user, tokens: {input: 238, output: 117037, cache_read: 16315320, cache_creation: 1259711}}
    - {seconds: 3107, tokens: {input: 346, output: 198057, cache_read: 12214631, cache_creation: 2062109}}
    - {seconds: 2784, after: "review findings: 0 high, 5 medium", tokens: {input: 102, output: 45662, cache_read: 2919872, cache_creation: 494772}}
    - {seconds: 1776, after: "controller lost: run 01a2ae26-954f-7050-809b-45707c47e91a on this host", tokens: {input: 138, output: 58615, cache_read: 4149478, cache_creation: 873519}}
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
