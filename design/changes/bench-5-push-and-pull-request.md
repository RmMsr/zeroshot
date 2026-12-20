Benchmark runs push their branch or open a pull request only on request (5/7)

A benchmark's result stays on a local branch. Some analysis and graders, such as CI, need it on the forge. See the Benchmarking criteria of the Solution Intent Record.

- `zeroshot bench run --push` pushes the benchmark branch after the run.
- `zeroshot bench run --allow-pr` also opens a draft pull request that is marked as a benchmark in its title. Its base is a pushed branch `zeroshot-bench/SCENARIO/base` at the scenario's start commit, never the default branch.
- Without these options nothing leaves the machine.
- The sample records the delivery level (local, pushed or pull request), the remote branch and the pull request link. Time spent on pushing and the pull request is recorded as its own part of the wall time.
- The delivery level is part of the sample's starting conditions and fingerprint.
