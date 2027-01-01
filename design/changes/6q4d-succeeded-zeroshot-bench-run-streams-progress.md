---
started_at: 2026-12-31T11:50:52Z
updated_at: 2027-01-01T01:17:08Z
issue_url:
requested_reviews:
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2ceb3-4321-7701-868a-c6f30e51c47e
runner_attempts: 5
runner_seconds: 18993
runner_stats:
---
`zeroshot bench run` streams its progress as NDJSON like `zeroshot run`

`zeroshot bench run` is silent on stdout until its sample is stored and reports progress only as text on stderr, so an agent cannot follow it the way it follows `zeroshot run`.

- `zeroshot bench run SCENARIO` writes only NDJSON to stdout, one object per line, as events happen.
- The status events of the measured run have the same format as those of a foreground `zeroshot run`.
- Events of a warm-up run and of a review grader can be told apart from those of the measured run.
- The start of the warm-up, measured run, delivery and grading is reported as an event instead of text on stderr.
- The last line is the current result document with `path` and `sample`, whenever a sample was stored.
- Exit codes and Ctrl-C behaviour do not change. Warnings and errors stay on stderr.
- CLI help, generated CLI references and the benchmarking guide describe the stream, and end-to-end tests cover a run with warm-up and grader.
- The delivery is marked as a breaking change.
