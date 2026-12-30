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
Benchmark comparison output is JSON by default and readable on request

`zeroshot bench compare` currently defaults to human-readable text and uses `--json` to select machine-readable output. Make JSON the default and add an explicit readable-output option. See the Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench compare SCENARIO` prints one JSON document with exact values by default.
- `zeroshot bench compare SCENARIO --as-text` prints the human-readable comparison.
- The existing `--json` option remains an explicit way to request JSON; `--json` and `--as-text` are mutually exclusive.
- CLI help, generated CLI references, benchmarking documentation, and parser and end-to-end tests cover both output modes.
