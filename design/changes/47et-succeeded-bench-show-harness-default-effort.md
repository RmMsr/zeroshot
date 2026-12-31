---
started_at: 2026-12-31T03:48:31Z
updated_at: 2026-12-31T10:54:51Z
issue_url:
requested_reviews:
merge_url: https://github.com/RmMsr/zeroshot/pull/11
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2cba2-9b18-7650-a526-b1d32ce16d5b
runner_attempts: 6
runner_seconds: 19853
runner_stats:
  runner: zeroshot 17.7.0
  tokens: {input: 1717, output: 1056672, cache_read: 96424248, cache_creation: 14188991}
  attempts:
    - {seconds: 3782, tokens: {input: 247, output: 159354, cache_read: 16883355, cache_creation: 1907087}}
    - {seconds: 4649, tokens: {input: 660, output: 370701, cache_read: 32794612, cache_creation: 4638298}}
    - {seconds: 3500, after: "review findings: 0 high, 3 medium", tokens: {input: 258, output: 173457, cache_read: 16864168, cache_creation: 2495922}}
    - {seconds: 1799, tokens: {input: 146, output: 86092, cache_read: 6014293, cache_creation: 1159259}}
    - {seconds: 4388, after: "review findings: 0 high, 1 medium", tokens: {input: 211, output: 131930, cache_read: 12887828, cache_creation: 1948420}}
    - {seconds: 1735, after: delivery_failed, tokens: {input: 195, output: 135138, cache_read: 10979992, cache_creation: 2040005}}
---
Benchmark comparisons show an effort that is not set as harness default (2/2)

When the runtime plan sets no effort, `bench compare` lists `unknown` for every agent node under "cannot be confirmed as equal". This looks like a recording error, although Zeroshot knows that the plan left the effort to the harness. See the Benchmarking criteria of the Solution Intent Record.

    PART                     BASELINE  COMPARED
    nodes.acceptance.effort  unknown   unknown
    nodes.code.effort        unknown   unknown
    nodes.worker.effort      unknown   unknown

- `bench compare`, `bench history` and the comparison of gradings show such an effort as `harness default`. In JSON its `state` is `harness_default`, distinct from `unknown`.
- Where Zeroshot itself disables reasoning because no effort is set, as on the Pi gateway lane, the effort is shown as `reasoning not enabled` instead, with the JSON `state` `reasoning_not_enabled`. This holds for every harness lane where Zeroshot does so.
- Efforts are compared per node:

  | One side              | Other side                                | Result                                                                                                     |
  | --------------------- | ----------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
  | `high`                | `low`                                     | different                                                                                                  |
  | harness default       | `high`                                    | different                                                                                                  |
  | harness default       | harness default                           | equal if harness, harness version and resolved model are known and equal, otherwise not confirmed as equal |
  | reasoning not enabled | reasoning not enabled                     | equal                                                                                                      |
  | reasoning not enabled | any other known effort or harness default | different                                                                                                  |

- In text output, the effort takes one line for all agent nodes when their values and result are the same, e.g. `all 3 agent nodes`. Otherwise each node keeps its own row. JSON always lists every node.
- Stored samples and fingerprints do not change. Samples from before this change are shown the same way.
- The benchmarking guide explains `harness default` and `reasoning not enabled`, that personal harness settings can change the harness default unnoticed and should be tagged, and that efforts per node need an exact runtime plan instead of a uniform one.
- Tests cover each row of the table, nodes with different efforts in one graph and a comparison across two harnesses.
