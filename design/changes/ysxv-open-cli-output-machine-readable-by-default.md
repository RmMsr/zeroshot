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
Benchmark history output is JSON by default and readable on request

`zeroshot bench history` prints text by default and needs `--json` for machine-readable output, although agents are its primary users. See the general principles of the Solution Intent Record.

- `zeroshot bench history SCENARIO` prints one JSON document with exact values by default.
- `zeroshot bench history SCENARIO --as-text` prints the human-readable history.
- `--json` remains an explicit way to request JSON. `--json` and `--as-text` are mutually exclusive.
- The output and options of commands outside `zeroshot bench` do not change.
- CLI help, generated CLI references and the benchmarking guide describe both output modes, and parser and end-to-end tests cover them.
