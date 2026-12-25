---
started_at:        # ISO UTC timestamp of started work
updated_at:        # ISO UTC timestamp of last action
issue_url:         # Optional link to a source issue
requested_reviews: full # full, code-quality, end-to-end or none; empty takes the configured default
merge_url:         # Optional link to the delivery's merge request / pull request
runner_type:       # Runner type (e.g. zeroshot)
runner_instance:   # Optional runner-internal identifier (never a plain host name)
runner_reference:  # Unique identifier inside the runner
runner_attempts:   # How often the change was handed to a runner
runner_seconds:    # Sum of duration the runners worked from start to finish
runner_stats:      # Runner and version, token usage in total and per attempt
---
`zeroshot bench add` creates a benchmark scenario from a historic commit (1/7)

Benchmarking needs repeatable tasks, and replaying a change the project already made is the most useful one. See the benchmark scenario in the Domain section and the Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench add --from-commit SHA [--name NAME]` writes `.zeroshot/benchmarks/NAME.json` into the checkout. It holds the repository, the commit's parent as start commit, the commit itself as reference and the run input.
- The run input comes from `--input FILE`; without it the commit message is used. For a merge commit the first parent is the start commit.
- A scenario may name a graph or profile and a runtime plan. Without them the benchmark uses what a normal run in this project would use.
- The scenario format is versioned and closed: unknown fields and a start commit that does not exist are rejected with a recovery hint.
- `zeroshot bench list` shows the scenarios of the checkout with name, start commit and validity.
