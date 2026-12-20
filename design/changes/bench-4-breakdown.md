Benchmark samples break down time, usage and cost (4/7)

A sample's totals do not show where time and tokens go, which is what tuning a graph or runtime plan needs. See the Benchmarking criteria of the Solution Intent Record.

- Wall time is split into agent time, tool time and waiting time. A part a harness does not report is recorded as unknown, never as zero.
- Each sample records per node: executions, retries, loop iterations, time and token usage. The node values add up to the run totals.
- Cost is recorded when the harness reports it, in total and per node. Otherwise it is absent; it is never estimated.
- Tests cover a graph with a retry loop and a harness that reports no time split.
