---
started_at: 2026-12-31T11:50:52Z
updated_at: 2026-12-31T17:11:05Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/13
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2ccef-386a-7121-90e0-a4a38f36ddcd
runner_attempts: 3
runner_seconds: 13764
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 1015, output: 647433, cache_read: 55303780, cache_creation: 7909606}
  attempts:
    - {seconds: 7905, tokens: {input: 350, output: 230970, cache_read: 23058656, cache_creation: 2877081}}
    - {seconds: 3349, tokens: {input: 454, output: 256350, cache_read: 19238917, cache_creation: 2945178}}
    - {seconds: 2510, after: "review findings: 0 high, 3 medium", tokens: {input: 211, output: 160113, cache_read: 13006207, cache_creation: 2087347}}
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
