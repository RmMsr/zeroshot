---
description: 'Create benchmark scenarios from historic commits, edit the scenario file and list the scenarios of a checkout.'
---

# Create benchmark scenarios

A benchmark scenario is a repeatable task for measuring a workflow: a start commit and a run input.
Replaying a change your project already made is the typical one. Scenarios are JSON files in
`.zeroshot/benchmarks/` at the root of the checkout. Creating and listing them needs Git, but no
account, target or network access.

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
