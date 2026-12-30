---
started_at: 2026-12-30T13:52:47Z
updated_at: 2026-12-30T17:34:36Z
issue_url:
requested_reviews:
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2c7ea-531e-7c40-8636-4f22347e5f60
runner_attempts: 2
runner_seconds: 13296
runner_stats:
---
Benchmark scenarios are added with `zeroshot bench add-scenario`

The command name `bench add` does not say what it creates. Rename it to `bench add-scenario` so the user-facing command identifies the scenario it adds. See the Benchmark scenario domain and Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench add-scenario --from-commit SHA [--name NAME]` creates a scenario in `.zeroshot/benchmarks/`.
- The old `zeroshot bench add` command is no longer accepted.
- CLI help, generated CLI references, the benchmarking guide, recovery hints, and parser and end-to-end tests use the new name.
