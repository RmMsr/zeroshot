---
started_at: 2026-12-25T00:48:26Z
updated_at: 2026-12-25T19:51:13Z
issue_url:
requested_reviews: full
merge_url: https://github.com/RmMsr/zeroshot/pull/1
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2aea6-462f-7e53-aa29-e9cd2d76c323
runner_attempts: 11
runner_seconds: 30537
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 319286, output: 743960, cache_read: 64792770, cache_creation: 7863676, incomplete: true}
  attempts:
    - {seconds: 3, tokens: unknown}
    - {seconds: 3, after: "failed to start: could not create the run worktree .worktrees/p8py: git worktree add -b intent-factory/p8py .worktrees/p8py fork/intent-factory failed: Preparing worktree (new branch 'intent-factory/p8py') fatal: cannot lock ref 'refs/heads/intent-factory/p8py': 'refs/heads/intent-factory' exists...", tokens: unknown}
    - {seconds: 8146, after: "failed to resume: could not create the run worktree .worktrees/p8py: git worktree add -b intent-factory/p8py .worktrees/p8py fork/intent-factory failed: Preparing worktree (new branch 'intent-factory/p8py') fatal: cannot lock ref 'refs/heads/intent-factory/p8py': 'refs/heads/intent-factory' exist...", tokens: {input: 317936, output: 62016, cache_read: 9938308, cache_creation: 0}}
    - {seconds: 12, after: stopped by user, tokens: unknown}
    - {seconds: 9103, after: stopped by user, tokens: {input: 238, output: 117037, cache_read: 16315320, cache_creation: 1259711}}
    - {seconds: 3107, tokens: {input: 346, output: 198057, cache_read: 12214631, cache_creation: 2062109}}
    - {seconds: 2784, after: "review findings: 0 high, 5 medium", tokens: {input: 102, output: 45662, cache_read: 2919872, cache_creation: 494772}}
    - {seconds: 2351, after: "controller lost: run 01a2ae26-954f-7050-809b-45707c47e91a on this host", tokens: {input: 138, output: 58615, cache_read: 4149478, cache_creation: 873519}}
    - {seconds: 2747, tokens: {input: 345, output: 193772, cache_read: 13037962, cache_creation: 2150249}}
    - {seconds: 468, after: "review findings: 0 high, 2 medium", tokens: unknown}
    - {seconds: 1813, after: "controller lost: run 01a2ae9f-256a-7202-a68a-362dd1802268 on this host", tokens: {input: 181, output: 68801, cache_read: 6217199, cache_creation: 1023316}}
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
