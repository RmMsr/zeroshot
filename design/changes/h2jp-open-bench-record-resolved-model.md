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
Benchmark samples record the model that really ran (1/2)

A runtime plan can name a model alias such as `default`. The sample records only that alias, so when the harness resolves it to another model, old and new samples have the same fingerprint and compare as equal. See the Benchmarking criteria of the Solution Intent Record.

- Each sample records per agent node the model that the harness reported for the node's own agent, next to the requested model. Models used only by subagents or helper calls of the harness do not count.
- If the executions of one node ran on several models, all of them are recorded.
- The resolved model is part of the starting conditions and the fingerprint. `bench compare`, `bench history` and the comparison of a repeated grading name it when it differs.
- When a harness does not report its model, the resolved model is unknown. The requested model is never recorded in its place, and the run does not fail.
- Samples and gradings stored before this change stay readable and keep their stored fingerprint. Their resolved model is unknown.
- The benchmarking guide describes the resolved model and names the harnesses that report it.
- Tests cover an alias that resolves to different models in two samples, a node that ran on two models, a harness that reports no model and a sample stored without the field.
