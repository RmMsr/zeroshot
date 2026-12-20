Benchmark samples can be graded by a check command or a review (6/7)

Time and tokens alone reward cheap, poor results. A grader adds a quality signal, but a review grader changes with its own runtime, so its configuration is kept apart from the benchmarked run and made transparent. See the Benchmarking criteria of the Solution Intent Record.

- A scenario may name a check command. It runs after the benchmark in a clean checkout of the result, and the sample records pass or fail with the exit code.
- A scenario may name a review grader with its own graph and runtime plan, independent of the benchmarked run. The sample records the number of high, medium and low findings.
- Each grading records the grader's full configuration and resolved versions, in the shape of the starting conditions, and its own time and token usage. Grader time and tokens are never part of the sample's measurements.
- `zeroshot bench grade SAMPLE` grades an existing sample from its stored patch. `--grader FILE` uses another grader configuration and `--like OTHER-SAMPLE` the one recorded with another sample; the output names every part of that configuration that could not be matched exactly.
- A grading is added to the sample. Earlier gradings stay.
- A scenario without a grader gives samples with the run outcome only.
