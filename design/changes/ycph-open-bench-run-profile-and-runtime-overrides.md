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
Benchmark runs can override the profile and runtime for experiments

Benchmark experiments commonly change the selected profile or apply one agent runtime across all agent nodes. `zeroshot bench run` should support these overrides without editing the scenario. See the Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench run SCENARIO --profile NAME` uses a named local profile for the measured run.
- `zeroshot bench run SCENARIO --uniform-runtime-config FILE` expands one agent configuration, including harness, provider, model and effort, across every agent node.
- `zeroshot bench run SCENARIO --runtime-config FILE` accepts an exact runtime plan when nodes need different lanes, models, efforts or session scopes.
- The CLI documents and tests precedence and conflict rules between these options and the scenario's `graph`, `profile` and `runtimePlan` fields; ambiguous combinations are rejected.
