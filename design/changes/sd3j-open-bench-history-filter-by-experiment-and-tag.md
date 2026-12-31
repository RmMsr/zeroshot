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
Filter benchmark history by experiment and tag

`zeroshot bench history` lists all samples of a scenario, but users cannot narrow that history to one experiment or one tag. Add filters to the existing history command; do not create a separate subcommand.

- `zeroshot bench history SCENARIO --experiment NAME` lists only samples belonging to that experiment.
- `zeroshot bench history SCENARIO --tag KEY=VALUE` lists only samples carrying that tag.
- Filtering only selects stored samples; it does not modify sample data or start a run.
