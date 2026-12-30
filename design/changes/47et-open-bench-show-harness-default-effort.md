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
