---
started_at:        # ISO UTC timestamp of started work
updated_at:        # ISO UTC timestamp of last action
issue_url:         # Optional link to a source issue
requested_reviews: # full, code-quality, end-to-end or none; empty takes the configured default
merge_url:         # Optional link to the delivery's merge request / pull request
runner_type:       # Runner type (e.g. zeroshot)
runner_instance:   # Optional runner-internal identifier (never a plain host name)
runner_reference:  # Unique identifier inside the runner
runner_attempts:   # How often the change was handed to a runner
runner_seconds:    # Sum of duration the runners worked from start to finish
runner_stats:      # Runner and version, token usage in total and per attempt
---
Benchmark scenarios are added with `zeroshot bench add-scenario`

The command name `bench add` does not say what it creates. Rename it to `bench add-scenario` so the user-facing command identifies the scenario it adds. See the Benchmark scenario domain and Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench add-scenario --from-commit SHA [--name NAME]` creates a scenario in `.zeroshot/benchmarks/`.
- The old `zeroshot bench add` command is no longer accepted.
- CLI help, generated CLI references, the benchmarking guide, recovery hints, and parser and end-to-end tests use the new name.
