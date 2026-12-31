---
started_at: 2026-12-31T08:51:11Z
updated_at: 2026-12-31T14:38:55Z
issue_url:
requested_reviews: full
merge_url: https://github.com/RmMsr/zeroshot/pull/12
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2cc69-3f2e-7e21-a121-0309c8eecb3d
runner_attempts: 3
runner_seconds: 10730
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 464, output: 272929, cache_read: 22609105, cache_creation: 4011460}
  attempts:
    - {seconds: 2518, tokens: {input: 173, output: 117354, cache_read: 8996384, cache_creation: 1741178}}
    - {seconds: 6051, tokens: {input: 106, output: 28910, cache_read: 3378536, cache_creation: 507186}}
    - {seconds: 2161, after: conflicts with with-intent-factory, tokens: {input: 185, output: 126665, cache_read: 10234185, cache_creation: 1763096}}
---
Filter benchmark history by experiment and tag

`zeroshot bench history` lists all samples of a scenario, but users cannot narrow that history to one experiment or one tag. Add filters to the existing history command; do not create a separate subcommand.

- `zeroshot bench history SCENARIO --experiment NAME` lists only samples belonging to that experiment.
- `zeroshot bench history SCENARIO --tag KEY=VALUE` lists only samples carrying that tag.
- Filtering only selects stored samples; it does not modify sample data or start a run.
