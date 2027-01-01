---
started_at: 2026-12-31T08:51:11Z
updated_at: 2027-01-01T05:59:47Z
issue_url:
requested_reviews: full
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2cfa7-1a76-7523-8ca1-64b84e7abbcb
runner_attempts: 5
runner_seconds: 16990
runner_stats:
---
Filter benchmark history by experiment and tag

`zeroshot bench history` lists all samples of a scenario, but users cannot narrow that history to one experiment or one tag. Add filters to the existing history command; do not create a separate subcommand.

- `zeroshot bench history SCENARIO --experiment NAME` lists only samples belonging to that experiment.
- `zeroshot bench history SCENARIO --tag KEY=VALUE` lists only samples carrying that tag.
- Filtering only selects stored samples; it does not modify sample data or start a run.
