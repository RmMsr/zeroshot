---
started_at: 2026-12-31T03:48:31Z
updated_at: 2026-12-31T08:30:15Z
issue_url:
requested_reviews:
merge_url:
runner_type: zeroshot
runner_instance:
runner_reference: zeroshot:01a2cb08-d4b9-7792-a348-c3cc8182eb90
runner_attempts: 5
runner_seconds: 16867
runner_stats:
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

<!-- intent-factory:runner-feedback -->
## Runner feedback

Unexpected errors during acceptance, neither attributed to this change:

- `native_v2_cli_bench_run`: `stopping::a_controller_killed_after_a_measured_invocation_loses_only_what_is_unknown` failed once in the sharded run because the tokens of the first process were not recorded before the kill. It passed 3 of 3 times alone. The reviewer judged it a timing problem under load.
- 6 steering tests in `native_v2_cli::local::inspection` fail inside a Zeroshot run, because the steering guard refuses descendants of a Zeroshot node (`node messages require an authorized --network`). They still need one run outside a Zeroshot run.
