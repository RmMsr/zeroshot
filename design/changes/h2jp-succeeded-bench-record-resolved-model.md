---
started_at: 2026-12-30T21:21:26Z
updated_at: 2026-12-30T22:48:20Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/10
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2c8d4-6043-7cd3-8d2d-b82df1acc7cb
runner_attempts: 1
runner_seconds: 5214
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 8867, output: 262887, cache_read: 33643414, cache_creation: 3069978}
  attempts:
    - {seconds: 5214, tokens: {input: 8867, output: 262887, cache_read: 33643414, cache_creation: 3069978}}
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

<!-- intent-factory:runner-feedback -->
## Runner feedback

Edge cases found in review, both non-blocking and left open:
- Pi, openai-completions API: a provider that leaves `model` out of its chunks looks the same as one that confirmed the requested name, so the requested name is recorded as the resolved model. Pi's output gives no way to tell the two apart.
- Pi and Claude transcripts do not mark the models unknown when an output record is oversized or malformed. If the lost record were the only one naming a second model, the resolvedModels list would look complete. Calling models.add(None) there would close the gap.
