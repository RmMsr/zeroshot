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
Benchmark samples record their starting conditions (3/7)

A sample says how a run went, but not under which conditions, so a difference between two samples cannot be attributed. Nodes of one graph can run on different harnesses, so the conditions are recorded per node. See the Benchmarking criteria of the Solution Intent Record.

- Each sample records for the run: Zeroshot version, target, size, the graph and the runtime plan in full and as digest, and the Active Memory state (enabled scopes and the identity of the lessons snapshot the run read).
- Each sample records per agent node: harness, harness version, provider, model and effort.
- Each sample describes the host: operating system, CPU model, core count, memory and a stable host identifier that does not reveal the host name.
- Each sample carries a fingerprint: a digest over the run and node conditions, without host description, tags and times. Two runs under equal conditions have the same fingerprint.
- A condition that cannot be determined, such as a harness version, is recorded as unknown and does not fail the run.
