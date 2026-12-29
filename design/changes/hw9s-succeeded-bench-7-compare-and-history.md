---
started_at: 2026-12-28T15:41:06Z
updated_at: 2026-12-29T03:18:28Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/7
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2bf6e-62f3-7e43-ab90-cb734d6ed88b
runner_attempts: 2
runner_seconds: 6537
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 308, output: 234327, cache_read: 21804525, cache_creation: 2280524}
  attempts:
    - {seconds: 238, tokens: {input: 19, output: 13738, cache_read: 979751, cache_creation: 206381}}
    - {seconds: 6299, after: stopped by user, tokens: {input: 289, output: 220589, cache_read: 20824774, cache_creation: 2074143}}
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
