---
description: 'Create benchmark scenarios from historic commits, run them locally and store each measured run as a sample.'
---

# Benchmark a workflow

A benchmark measures how a workflow solves a task that you can repeat. The task is a scenario: a
start commit and a run input. Replaying a change your project already made is the typical one. Each
measured run is stored as a sample with its outcome, duration, token usage and resulting change.

Scenarios are JSON files in `.zeroshot/benchmarks/` at the root of the checkout. Creating and listing
them needs Git, but no account, target or network access. Running one is a normal
[local run](../concepts/targets.md) with the connections and costs of its workflow.

## Create a scenario from a commit

Name the commit whose change you want to replay:

```console
zeroshot bench add --from-commit 3f9c2ab --name status-json
```

This writes `.zeroshot/benchmarks/status-json.json` and prints the scenario's `name`, `path`,
`repository`, `startCommit` and `referenceCommit`. `repository` is `null` when the scenario has none.

- The start commit is the parent of the named commit. For a merge commit it is the first parent. A
  commit without a parent cannot be replayed.
- The run input is `{"task": "MESSAGE"}` with the full commit message, which fits the built-in
  templates. Pass `--input FILE` to embed your own JSON instead. Check the message first: it may
  describe the solution instead of the task.
- Names have 1–64 letters, digits, `_` or `-` and start with a letter or digit. Without `--name`,
  the name is `commit-` and the first 12 characters of the commit hash.
- An existing scenario is never overwritten. Choose another name or delete the file.

To share scenarios, commit the files. If your project ignores `.zeroshot/`, adjust that rule or add
them with `git add -f`.

## Scenario file

```json
{
  "schema": "zeroshot.benchmark-scenario/v1",
  "repository": "https://github.com/acme/widgets.git",
  "startCommit": "8d1f0c7be2a94356f1d20c9b7a4e6835d0c1f2ab",
  "referenceCommit": "3f9c2ab4d5e60718293a4b5c6d7e8f9012345678",
  "input": {
    "task": "Add JSON output to the status command"
  }
}
```

| Field             | Required | Content                                                                        |
| ----------------- | -------- | ------------------------------------------------------------------------------ |
| `schema`          | yes      | Format version, exactly `zeroshot.benchmark-scenario/v1`                       |
| `repository`      | no       | Remote URL without credentials; left out when no single remote can be selected |
| `startCommit`     | yes      | Full hash of the commit to start from                                          |
| `referenceCommit` | no       | Full hash of the historic change                                               |
| `input`           | yes      | Run input as embedded JSON                                                     |
| `graph`           | no       | Path of a graph JSON file                                                      |
| `profile`         | no       | Saved profile as `[SCOPE:]NAME`, like `zeroshot run --profile`                 |
| `runtimePlan`     | no       | Path of an exact runtime plan JSON file, like `zeroshot run --runtime-config`  |

The file name without `.json` is the scenario name. Unknown fields are rejected.

`bench add` stores the remote of the checked-out branch's upstream as `repository`. If the branch has
no upstream, or its remote is not usable, for example because the URL holds credentials, the only
usable remote is stored. With none or several, the field is left out. To record a specific remote,
configure an upstream before you run `bench add` or edit the file.

## Choose a graph, profile or runtime plan

`bench add` leaves out `graph`, `profile` and `runtimePlan`. The scenario then stands for what a
normal run uses: your default profile. Edit the file to choose something else:

| Fields                      | Meaning                                    |
| --------------------------- | ------------------------------------------ |
| none                        | The default profile                        |
| `profile`                   | The named profile                          |
| `runtimePlan`               | The default profile with this runtime plan |
| `profile` and `runtimePlan` | The named profile with this runtime plan   |
| `graph` and `runtimePlan`   | This graph with this runtime plan          |

`graph` cannot be combined with `profile`, and it needs a `runtimePlan` because a graph file has no
default runtime. Both paths are relative to the checkout root and must stay inside it: absolute
paths, `..` and symbolic links that lead outside the checkout are rejected. See the
[RuntimePlan reference](../reference/runtime-plan.md) for the exact runtime format.

## List scenarios

```console
zeroshot bench list
```

The JSON output holds every scenario's `name`, `startCommit` and whether it is `valid`. An invalid
scenario also has a `problem` that says what is wrong and how to fix it. The most common one is a
start commit missing from a shallow clone; `git fetch --unshallow` fetches it.

The check covers the file, the start commit and the files named by `graph` and `runtimePlan`. It
does not check that a profile exists, since profiles belong to you and not to the checkout, and it
does not replace the admission checks of a run.

## Run a scenario

```console
zeroshot bench run status-json
```

The command starts a local run of the scenario, waits for its end and stores one sample. It prints
the sample and its folder as one JSON document when it is done. Progress goes to stderr, including
the run ID, so you can follow the run with `zeroshot watch RUN_ID` in another terminal.

| Option              | Effect                                                                                   |
| ------------------- | ---------------------------------------------------------------------------------------- |
| `--experiment NAME` | Records the sample as part of this experiment. Without it, the sample is a baseline      |
| `--tag KEY=VALUE`   | Stores a label with the sample. Repeat it for several labels; each key may occur once    |
| `--warmup`          | First runs the scenario once without measuring it, for example to fill dependency caches |

To compare a baseline with a change to your workflow, run the scenario several times for each. One
sample says little, because agents solve the same task differently every time.

The warm-up is a complete run with its own token costs. It leaves no sample, branch or patch. If it
fails, the command reports that and still performs the measured run.

### Workflows that deliver

A benchmark never publishes its result. A graph with a node that delivers to a repository, comment or
issue is refused before anything starts, also when it comes from your default profile. Select a
workflow without delivery: name another `profile` in the scenario, or a `graph` with its
`runtimePlan`. Save such a profile with
[`zeroshot profile set`](../zeroshot-cli.md#zeroshot-profile-set).

### What the run sees

Each run works in a new temporary checkout outside your repository. It contains the start commit, the
history before it and the patterns of your `.git/info/exclude`. It does not contain:

- later commits, among them the reference commit, and other branches, tags or remotes
- uncommitted, untracked or ignored files, such as installed dependencies or `.env`
- the repository's local Git configuration
- the content of submodules and of Git LFS files, which stay pointer files

A normal run would find the solution in the history if it were there. The scenario's input and lessons
from earlier runs can still describe it.

[Active Memory](active-memory.md) recalls the lessons of your repository as configured in the runtime
plan. The [postmortem](active-memory.md#configuration) is always off, so repeated runs of one task
neither change your lessons nor pay for learning them. `zeroshot memory init` skips benchmark runs.

Your files, index, current branch, stash and remotes stay unchanged. The only additions to your
repository are the result branch and its objects.

## Read a sample

Samples are private files in the [Zeroshot state folder](active-memory.md#persistence-and-run-completion),
by default `~/.local/state/zeroshot` on Linux and macOS:

```text
benchmarks/SCENARIO/SAMPLE-ID/sample.json
benchmarks/SCENARIO/SAMPLE-ID/result.patch
```

A folder without `sample.json` is not a sample. It is left over from an interrupted command.

| Field        | Content                                                                                  |
| ------------ | ---------------------------------------------------------------------------------------- |
| `schema`     | Format version, `zeroshot.benchmark-sample/v1`                                           |
| `id`         | Sample ID. IDs sort by creation time                                                     |
| `scenario`   | The scenario's `name`, `startCommit` and `digest`                                        |
| `startedAt`  | Start of the measured run in milliseconds since 1970                                     |
| `role`       | `baseline` or `experiment`                                                               |
| `experiment` | Name of the experiment, only for that role                                               |
| `tags`       | Labels given with `--tag`                                                                |
| `outcome`    | `status` is `succeeded` or `failed`. A failure has a `reason`                            |
| `wallTimeMs` | Time from submitting the run until its end was observed                                  |
| `tokenUsage` | Tokens as [reported by the run](observe-and-control.md), or `null` when it reported none |
| `retries`    | Repeated loop rounds, or `null` when they could not be determined                        |
| `runId`      | The run, for `zeroshot status`, `zeroshot logs` and `zeroshot watch`                     |
| `branch`     | Local branch with the result, or `null` when it could not be collected                   |
| `headCommit` | Commit of that branch, or `null`                                                         |

`retries` counts every round of a loop after its first, over all loops of the graph and each time a
loop is entered. A review loop that passes in its third round has 2 retries. Repeated attempts of a
single node are not counted.

`digest` identifies the task. It is the SHA-256 of the scenario's `schema`, `repository`,
`startCommit`, `referenceCommit` and `input`, written as compact JSON with sorted keys and `null` for
missing fields. `graph`, `profile` and `runtimePlan` are left out because they select how the task is
solved: samples with the same digest solved the same task, even with different workflows.

The reason of a failed outcome is the one that the run reports, with two additions:

- `suspended`: the run stopped to wait, for example for an answer. Nobody answers a benchmark, so it
  is force-stopped.
- `controller_lost`: the run's controller process died.

### Inspect the result

All final files that Git does not ignore become one commit on the start commit, also when the agent
made commits itself or left a merge unfinished. Compare it with the change your project made:

```console
git diff START_COMMIT zeroshot-bench/status-json/SAMPLE-ID
git diff REFERENCE_COMMIT zeroshot-bench/status-json/SAMPLE-ID
```

`result.patch` holds the same change for `git apply`. If the run changed nothing, the patch is empty
and the branch points to the start commit.

Result branches are never pushed or removed for you. Delete those of a scenario when you no longer
need them; the samples and patches stay:

```console
git for-each-ref --format='%(refname:short)' refs/heads/zeroshot-bench/status-json/ | xargs git branch -D
```

A branch named `zeroshot-bench` or `zeroshot-bench/SCENARIO` would be in the way of the result
branches. The command asks you to rename it before it starts anything.

## Exit code and interruption

The exit code is 0 as soon as the complete sample is stored. That includes a sample whose run failed,
because the failure is a result: read `outcome.status`. Any other exit code means that there is no
complete sample.

- **Ctrl-C during the measured run** force-stops the run and stores its sample as `failed`, with the
  exit code 0. Press it once and wait for the output.
- **Ctrl-C before that**, for example during the warm-up, stops and cleans up without a sample.
- **The result cannot be collected**, for example because the disk is full: the sample is stored with
  `branch` and `headCommit` set to `null`, the exit code is not 0, and the temporary checkout stays.
  The message names its path, so you can rescue the files and then delete the folder.
- **The command itself is killed**: the run continues without anyone to store its sample. Stop it with
  [`zeroshot force-stop RUN_ID`](observe-and-control.md#stop-only-with-explicit-intent) and delete its
  checkout in the `zeroshot-worktrees/benchmarks` folder beside the state folder.
