---
started_at: 2026-12-31T08:51:11Z
updated_at: 2026-12-31T09:27:00Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/12
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2cb4b-d33f-7111-b07c-1996284a7be4
runner_attempts: 1
runner_seconds: 2149
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 173, output: 117354, cache_read: 8996384, cache_creation: 1741178}
  attempts:
    - {seconds: 2149, tokens: {input: 173, output: 117354, cache_read: 8996384, cache_creation: 1741178}}
---
Filter benchmark history by experiment and tag

`zeroshot bench history` lists all samples of a scenario, but users cannot narrow that history to one experiment or one tag. Add filters to the existing history command; do not create a separate subcommand.

- `zeroshot bench history SCENARIO --experiment NAME` lists only samples belonging to that experiment.
- `zeroshot bench history SCENARIO --tag KEY=VALUE` lists only samples carrying that tag.
- Filtering only selects stored samples; it does not modify sample data or start a run.
