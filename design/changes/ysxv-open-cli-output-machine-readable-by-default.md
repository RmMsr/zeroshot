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
CLI output is machine-readable by default

The Zeroshot CLI has agents as primary users, so machine-readable output is the default. Commands that offer additional human-readable output do so through an explicit `--as-...` parameter, such as `--as-text`, rather than making text the default.

- Commands default to machine-readable output.
- Commands may offer human-readable formats only through an explicit `--as-...` parameter.
- CLI help documents the available output formats and the meaning of each `--as-...` option.
