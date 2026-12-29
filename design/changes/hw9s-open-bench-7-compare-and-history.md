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
`zeroshot bench compare` and `bench history` show samples against the recent baseline (7/7)

Stored samples are not used yet. The baseline is what mainline recently did; experiments are compared with it and never become part of it. See the Benchmarking flow and criteria of the Solution Intent Record.

- `zeroshot bench history SCENARIO` lists the scenario's samples over time with role, experiment name, outcome and measurements, and marks each point where the fingerprint changed together with the conditions that differ.
- `zeroshot bench compare SCENARIO --experiment "NAME"` shows, per measurement, the experiment's samples, the baseline and the difference in absolute and relative terms. Without `--experiment` it compares the newest baseline sample with the baseline before it, to show drift.
- The baseline is the baseline samples of the same scenario digest within the last 7 days; `--window DAYS` changes that. Experiment samples are never part of it.
- When the window holds no baseline sample, the command says that the baseline is stale and names the `bench run` command that renews it, instead of comparing.
- The comparison lists the starting conditions that differ between the compared samples and the baseline.
- Single values and their range are shown. With fewer than three samples on a side the comparison is still shown in full, with a warning that it rests on few samples.
- Grading results are compared only between samples graded with the same grader configuration.
- Both commands support text and JSON output.
